import {
  initThreadPool,
  parallel_sum,
  road_cost_table,
  type Simulation,
  service_table,
  snapshot_layout,
  thread_count,
  ticks_per_second,
  turn_lane_cost,
} from "../wasm/chizu_wasm.js";
import { DEV_TOOLS } from "./dev-tools.ts";
import { loadWasm } from "./load-wasm.ts";
import { ChunkSync } from "./map/chunk-sync.ts";
import { LayerSender, TrafficSender } from "./map/layer-sync.ts";
import { hasMoverPaths } from "./map/mover-interpolation.ts";
import type {
  ChunkData,
  CommandMessage,
  HistoryMove,
  HistoryStep,
  MainToWorker,
  MoverArea,
  Outcome,
  WorkerToMain,
} from "./protocol/messages.ts";
import { isParking, OVERVIEW_LENGTH, serviceCode } from "./protocol/messages.ts";
import { layout } from "./protocol/snapshot.ts";
import { startSimulation } from "./save/worker-side.ts";
import { advanceWithin, stepBudget, tickRate } from "./speed.ts";
import { TICKS_PER_DAY } from "./utility-trend.ts";

const SUM_N = 10_000_000;
const FRAME_MS = 1000 / 60;
// 処理が追いつかないときに取り戻す遅れの上限（実時間の秒）。超えた分は捨てる
const MAX_BACKLOG_SECONDS = 0.25;
// 1 回に続けて tick を進める時間の目安。大きな街の最高速では計算が追いつかず、遅れの上限の分をまとめて進めると、
// そのあいだ画面の数字が止まり、押したボタンも待たされる
const MAX_TURN_MS = 100;
// 1 回に送るチャンクの数の上限。見えていないチャンクの地形は種から作るので、まとめて作ると tick が遅れる
const CHUNKS_PER_FRAME = 32;

function reply(message: WorkerToMain, transfer: Transferable[] = []): void {
  self.postMessage(message, transfer);
}

const chunkSync = new ChunkSync();
const layerSender = new LayerSender();
const trafficSender = new TrafficSender();

// 画面の手元と版の違うチャンクを送る。マスの配列は移譲するので、送ったあとの Worker の側には残らない
function sendChunks(sim: Simulation): void {
  const picked = chunkSync.collect((cx, cy) => sim.chunk_tiles_version(cx, cy), CHUNKS_PER_FRAME);
  if (picked.length === 0) {
    return;
  }
  const chunks: ChunkData[] = picked.map(({ cx, cy, version }) => ({
    cx,
    cy,
    version,
    owned: sim.chunk_owned(cx, cy),
    tiles: sim.chunk_tiles(cx, cy).buffer as ArrayBuffer,
  }));
  reply(
    { kind: "chunks", chunks },
    chunks.map((c) => c.tiles),
  );
}

function setMoverView(sim: Simulation, area: MoverArea | null): void {
  const a = area ?? { minX: 0, minY: 0, maxX: 0, maxY: 0 };
  sim.set_mover_view(a.minX, a.minY, a.maxX, a.maxY, area === null);
}

// 記録の通し番号から、画面が振った番号を引く
const pending = new Map<number, number>();

function submit(sim: Simulation, id: number, command: CommandMessage): void {
  try {
    pending.set(sim.submit(command), id);
  } catch (error) {
    reply({ kind: "outcome", id, outcome: "Rejected", reason: String(error) });
  }
}

type Report = {
  seq: number;
  outcome: Outcome;
  reason?: string;
  railGaps?: number[];
  railTurns?: number[];
};

function sendOutcomes(sim: Simulation): void {
  for (const report of sim.take_reports() as Report[]) {
    const id = pending.get(report.seq);
    pending.delete(report.seq);
    if (id !== undefined) {
      reply({ kind: "outcome", id, ...report });
    }
  }
}

// 道路網は版が変わったときだけ、全体を送り直す。区間が増えて送る量が問題になったら、
// 見えているチャンクにかかる区間だけを、チャンクの版と一緒に送る形に変える
let sentNetworkRevision = -1;
function sendRoads(sim: Simulation): void {
  const revision = sim.network_version();
  if (revision === sentNetworkRevision) {
    return;
  }
  sentNetworkRevision = revision;
  const segments = sim.road_segments();
  const nodes = sim.road_nodes();
  const turnLanes = sim.turn_lane_arms();
  reply({ kind: "roads", revision, segments, nodes, turnLanes }, [
    segments.buffer,
    nodes.buffer,
    turnLanes.buffer,
  ]);
}

// 線路と駅は版が変わったときだけ、全体を送り直す。線路は数百本ほどで、道路網と同じ考え方で足りる。
// 踏切は道路を引いても生まれるので、道路網の版が変わったときは踏切の一覧を求め、前と違うときも送り直す。
// 閉じているかは毎 tick 変わるので、ここには入れず、三重バッファの枠で送る
// 線路の曲線は内側に建物が建っても変わるので、曲線の版が変わったときも送り直す
let sentRailRevision = -1;
let sentCourseVersion = -1;
let checkedNetworkRevision = -1;
let sentCrossings = "";
let sentChanges = "";
function sendRail(sim: Simulation): void {
  const revision = sim.rail_revision();
  const networkRevision = sim.network_version();
  const courseVersion = sim.rail_course_version();
  const railChanged = revision !== sentRailRevision || courseVersion !== sentCourseVersion;
  if (!railChanged && networkRevision === checkedNetworkRevision) {
    return;
  }
  const crossings = sim.rail_crossings();
  const crossingsKey = crossings.join(",");
  // 歩いて乗り換えられる組は、駅のあいだの歩道がつながっても変わる
  const changes = sim.change_walks();
  const changesKey = changes.join(",");
  checkedNetworkRevision = networkRevision;
  if (!railChanged && crossingsKey === sentCrossings && changesKey === sentChanges) {
    return;
  }
  sentChanges = changesKey;
  sentRailRevision = revision;
  sentCourseVersion = courseVersion;
  sentCrossings = crossingsKey;
  const tracks = sim.rail_tracks();
  const stations = sim.rail_stations();
  const lines = sim.rail_lines();
  const trainPaths = sim.train_paths();
  const crossovers = sim.rail_crossovers();
  const buses = sim.bus_network();
  const data = { tracks, stations, lines, crossings, trainPaths, crossovers, buses, changes };
  reply(
    { kind: "rail", revision, ...data },
    Object.values(data).map((v) => v.buffer),
  );
}

// 車を描く道筋は、新しく求めたものだけを送る。枠が指す道筋を画面が先に受け取れるよう、枠を書く前に送る
function sendMoverPaths(sim: Simulation): void {
  const data = sim.take_mover_paths();
  if (!hasMoverPaths(data)) {
    return;
  }
  reply({ kind: "mover-paths", data }, [data.buffer]);
}

// 信号の灯火は tick ごとに変わりうるので毎回求め、前と違うときだけ送る
let sentSignals = "";
function sendSignals(sim: Simulation): void {
  const lights = sim.signal_lights();
  const key = lights.join(",");
  if (key === sentSignals) {
    return;
  }
  sentSignals = key;
  reply({ kind: "signals", lights }, [lights.buffer]);
}

// 建物と街の数字は、建物の表か道路網が変わったときだけ全体を送り直す。足りない網の数は網のつながりで、
// 駐車場の寄る端は道路網で変わる
let sentBuildingsVersion = -1;
function sendBuildings(sim: Simulation): void {
  const version = sim.supply_version();
  if (version === sentBuildingsVersion) {
    return;
  }
  sentBuildingsVersion = version;
  const buildings = sim.buildings();
  const facilities = sim.facilities();
  const lots = sim.lots();
  const stats = [...sim.city_stats()];
  sentStats = stats.join(",");
  reply({ kind: "buildings", buildings, facilities, lots, stats, tick: sim.current_tick() }, [
    buildings.buffer,
    facilities.buffer,
    lots.buffer,
  ]);
}

// 停めてある車の台数は毎 tick 変わるが、画面に出す精度ではおよそ 1 秒に 1 回で足りる。送るのは前と数が違うときだけにする。
// 一時停止中は街が進まないので、最初の 1 回のあとはタイマーからは送らない。コマンドのあとはすぐ確かめる
const PARKED_INTERVAL_MS = 1000;
let lastParkedAt = Number.NEGATIVE_INFINITY;
let sentParked = "";
function sendParked(sim: Simulation, now: number, paused: boolean, force = false): void {
  const first = lastParkedAt === Number.NEGATIVE_INFINITY;
  if (!force && !first && (paused || now - lastParkedAt < PARKED_INTERVAL_MS)) {
    return;
  }
  lastParkedAt = now;
  const data = sim.parked();
  const key = data.join(",");
  if (key !== sentParked) {
    sentParked = key;
    reply({ kind: "parked", data }, [data.buffer]);
  }
}

// 需要は税率、幸福度、人口、職のない住民で、建物の表が変わらなくても動く。住民の数だけ数え直すので、間引いて送る。
// 送るのは前と数が違うときだけで、コマンドのあとはすぐ確かめる。一時停止中は街が進まないので、タイマーからは確かめない
const STATS_INTERVAL_MS = 500;
let lastStatsAt = Number.NEGATIVE_INFINITY;
let sentStats = "";
function sendCityStats(sim: Simulation, now: number, force = false): void {
  if (!force && now - lastStatsAt < STATS_INTERVAL_MS) {
    return;
  }
  lastStatsAt = now;
  const stats = [...sim.city_stats()];
  const key = stats.join(",");
  if (key !== sentStats) {
    sentStats = key;
    reply({ kind: "cityStats", stats, tick: sim.current_tick() });
  }
}

// 収支の見込みは全住民を数えて出すので、毎フレームは求めない。送るのは前と数が違うときだけにする。
// 税収は住民の動きで tick ごとに動くが、画面に出す精度ではこの間隔で足りる
const FINANCE_INTERVAL_MS = 500;
let lastFinanceAt = Number.NEGATIVE_INFINITY;
let lastFinance = "";
function sendFinance(sim: Simulation, now: number, force = false): void {
  if (!force && now - lastFinanceAt < FINANCE_INTERVAL_MS) {
    return;
  }
  lastFinanceAt = now;
  const values = [...sim.finance()];
  const key = values.join(",");
  if (key !== lastFinance) {
    lastFinance = key;
    reply({ kind: "finance", values });
  }
}

// 駅と路線の読み取り用の数。徒歩圏の世帯を数え直すので、間引いて送る。駅も路線もなければ送らない
// （前に送ったあとで全部なくなったときは、空の数を 1 回送って画面に消させる）
const RAIL_STATS_INTERVAL_MS = 1000;
let railStatsAt = Number.NEGATIVE_INFINITY;
let sentRailStats = false;
function sendRailStats(sim: Simulation, now: number, force = false): void {
  if (!force && now - railStatsAt < RAIL_STATS_INTERVAL_MS) {
    return;
  }
  railStatsAt = now;
  const stats = sim.rail_stats();
  const buses = sim.bus_stats();
  const empty = stats[0] === 0 && stats[1] === 0 && buses[0] === 0 && buses[1] === 0;
  if (empty && !sentRailStats) {
    return;
  }
  sentRailStats = !empty;
  reply({ kind: "rail-stats", tick: sim.current_tick(), stats, buses }, [
    stats.buffer,
    buses.buffer,
  ]);
}

// 人口と幸福度は建物の表が変わらなくても動く。住民の数だけ数え直すので、間引いて送る。
// 一時停止中は街が進まないので、最初の 1 回のあとは送らない。最初の 1 回を画面は基準にする
const OVERVIEW_INTERVAL_MS = 500;
let overviewSentAt = Number.NEGATIVE_INFINITY;
function sendOverview(sim: Simulation, now: number, paused: boolean, force = false): void {
  const first = overviewSentAt === Number.NEGATIVE_INFINITY;
  if (!force && !first && (paused || now - overviewSentAt < OVERVIEW_INTERVAL_MS)) {
    return;
  }
  overviewSentAt = now;
  // 固定の並びのあとに、止まっている道路網の並びが続く
  const all = [...sim.overview()];
  reply({
    kind: "overview",
    overview: all.slice(0, OVERVIEW_LENGTH),
    goals: [...sim.goals()],
    stalls: all.slice(OVERVIEW_LENGTH),
    isolated: [...sim.isolated_facilities()],
    lotShortage: [...sim.lot_shortage()],
    parkingShortage: [...sim.parking_shortage()],
    carless: [...sim.carless()],
    fires: [...sim.fires()],
    land: [...sim.owned_chunks()],
    tick: sim.current_tick(),
  });
}

// 幸福度が下がる理由は、住民全員を見て求める。画面が 1 日前と比べられるよう、ゲーム内の 6 時間ごとに送り、
// 詳細の欄が開いているあいだは、およそ 1 秒に 1 回送る
const CAUSES_INTERVAL_MS = 1000;
const CAUSES_INTERVAL_TICKS = TICKS_PER_DAY / 4;
let causesActive = false;
let causesSentAt = Number.NEGATIVE_INFINITY;
let causesSentTick = -1;
function sendHappinessCauses(sim: Simulation, now: number, force = false): void {
  const tick = sim.current_tick();
  const due =
    Math.floor(tick / CAUSES_INTERVAL_TICKS) !== Math.floor(causesSentTick / CAUSES_INTERVAL_TICKS);
  const watched =
    causesActive &&
    (force || (tick !== causesSentTick && now - causesSentAt >= CAUSES_INTERVAL_MS));
  if (!due && !watched) {
    return;
  }
  causesSentAt = now;
  causesSentTick = tick;
  reply({ kind: "happiness-causes", causes: [...sim.happiness_causes()], tick });
}

// 次に取り消す操作と、次にやり直す操作。時間がたつと取り消せなくなるので、タイマーからも確かめる
let sentHistory = "";
function sendHistory(sim: Simulation, moved: HistoryMove | null = null): void {
  const steps = sim.next_steps() as (string | number | null)[];
  const key = steps.join(",");
  if (key === sentHistory && moved === null) {
    return;
  }
  sentHistory = key;
  const step = (at: number) =>
    steps[at] === null
      ? null
      : ({ command: steps[at], tick: steps[at + 1] } as unknown as HistoryStep);
  reply({ kind: "history", undo: step(0), redo: step(2), moved });
}

function moveInHistory(sim: Simulation, action: "undo" | "redo"): void {
  const from = sim.current_tick();
  const command = (action === "undo" ? sim.undo() : sim.redo()) as
    | HistoryMove["command"]
    | undefined;
  if (command !== undefined) {
    sendHistory(sim, { action, command, from, to: sim.current_tick() });
    sendRailStats(sim, performance.now(), true);
  }
  sendAfterChange(sim);
}

// 操作で変わったものを、タイマーを待たずにすぐ送る
function sendAfterChange(sim: Simulation): void {
  sendOutcomes(sim);
  sendRoads(sim);
  sendRail(sim);
  sendSignals(sim);
  sendBuildings(sim);
  sendParked(sim, performance.now(), false, true);
  sendCityStats(sim, performance.now(), true);
  sendFinance(sim, performance.now(), true);
  sendOverview(sim, performance.now(), false, true);
  sendHappinessCauses(sim, performance.now(), true);
  layerSender.send(sim, reply, CHUNKS_PER_FRAME);
  trafficSender.send(sim, reply);
  sendHistory(sim);
}

// 実時間に合わせて tick を進める。何 tick 進めるかはここで決め、中核には整数の tick 数だけを渡す
function run(sim: Simulation): {
  setPaused: (paused: boolean) => void;
} {
  const perSecond = ticks_per_second();
  let last = performance.now();
  let budget = 0;
  let paused = false;
  setInterval(() => {
    const now = performance.now();
    const rate = tickRate(perSecond, sim.speed());
    const step = stepBudget(budget, now - last, rate, paused, MAX_BACKLOG_SECONDS);
    budget = step.budget;
    last = now;
    const done = advanceWithin(
      step.ticks,
      MAX_TURN_MS,
      () => performance.now(),
      (ticks) => sim.advance(ticks),
    );
    budget += step.ticks - done;
    sendMoverPaths(sim);
    sim.publish();
    sendOutcomes(sim);
    sendRoads(sim);
    sendRail(sim);
    sendSignals(sim);
    sendBuildings(sim);
    sendParked(sim, now, paused);
    if (!paused) {
      sendCityStats(sim, now);
    }
    sendFinance(sim, now);
    sendRailStats(sim, now);
    sendOverview(sim, now, paused);
    sendHappinessCauses(sim, now);
    sendHistory(sim);
    sendChunks(sim);
    layerSender.send(sim, reply, CHUNKS_PER_FRAME, now);
    trafficSender.send(sim, reply, now);
  }, FRAME_MS);
  return {
    setPaused: (p) => {
      paused = p;
      sim.set_paused(p);
    },
  };
}

// スレッドの Worker のスクリプトを取れないと、initThreadPool は失敗せずに待ち続ける
const THREAD_POOL_TIMEOUT_MS = 30_000;
function withTimeout<T>(work: Promise<T>, ms: number): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("スレッドを起こせない")), ms);
    work.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

const ready = (async () => {
  const wasm = await loadWasm((ratio) => reply({ kind: "download", ratio }));
  await withTimeout(initThreadPool(navigator.hardwareConcurrency), THREAD_POOL_TIMEOUT_MS);
  if (JSON.stringify(JSON.parse(snapshot_layout())) !== JSON.stringify(layout)) {
    throw new Error("三重バッファの配置が WASM と画面で食い違う。WASM をビルドし直す");
  }
  // 新しく始めるか、保存データから作り直すかは画面が決める
  const sim = await startSimulation();
  sim.advance(0);
  sendMoverPaths(sim);
  sim.publish();
  // 三重バッファを確保するとメモリが伸びることがある。伸びたあとの SharedArrayBuffer を渡す。
  // 枠の位置はこのあと変わらないので、のちにメモリが伸びても渡した SharedArrayBuffer の範囲に収まる
  const memory: unknown = wasm.memory.buffer;
  if (!(memory instanceof SharedArrayBuffer)) {
    throw new Error("WASM のメモリが SharedArrayBuffer でない");
  }
  const { setPaused } = run(sim);
  reply({
    kind: "ready",
    memory,
    snapshotOffset: sim.snapshot_offset(),
    threads: thread_count(),
    crossOriginIsolated: self.crossOriginIsolated,
    n: SUM_N,
    sum: parallel_sum(SUM_N),
    roadCosts: [...road_cost_table()],
    turnLaneCost: turn_lane_cost(),
    serviceTable: [...service_table()],
    seed: (JSON.parse(sim.save_meta()) as { seed: string }).seed,
  });
  return { sim, setPaused };
})();

ready.catch((error: unknown) => reply({ kind: "error", message: String(error) }));

self.addEventListener("message", async (event: MessageEvent<MainToWorker>) => {
  const message = event.data;
  try {
    const { sim, setPaused } = await ready;
    switch (message.kind) {
      case "command":
        // 適用はその場で済むので、止めているときも結果と道路をすぐ返す
        submit(sim, message.id, message.command);
        sendAfterChange(sim);
        if (message.command.kind === "SetLineFare") {
          // 押した運賃を、間引きを待たずに路線の一覧へ返す
          sendRailStats(sim, performance.now(), true);
        }
        break;
      case "undo":
      case "redo":
        moveInHistory(sim, message.kind);
        break;
      case "layers":
        layerSender.setActive(message.active);
        trafficSender.setActive(message.active);
        break;
      case "watch-happiness":
        causesActive = message.active;
        sendHappinessCauses(sim, performance.now(), true);
        break;
      case "pause":
        setPaused(message.paused);
        break;
      case "probe-service": {
        const { service, x, y } = message;
        const code = serviceCode(service);
        const results = [...sim.service_probe(code, x, y)] as (string | null)[];
        // 共同の駐車場は、届く範囲の中の車を持てない世帯の数も添える
        const carless = isParking(service) ? sim.carless_in_range(x, y) : 0;
        // 駅は、向きごとの出入口と徒歩圏の世帯の数も添える
        const doors = service === "Station" ? (sim.station_probe(x, y) as (number[] | null)[]) : [];
        const sites = [...sim.service_sites(code, x, y)].map((v) => Array.from(v as Float64Array));
        reply({ kind: "service-probe", service, x, y, results, sites, carless, doors });
        break;
      }
      case "probe-rail": {
        const { x0, y0, x1, y1, high } = message;
        const [reason, cost, a, b] = sim.rail_probe(x0, y0, x1, y1, high) as [
          string | null,
          number,
          number,
          number,
        ];
        reply({ kind: "rail-probe", x0, y0, x1, y1, high, reason, cost, ramps: [a, b] });
        break;
      }
      case "day-waiting": {
        const values = sim.day_waiting();
        reply({ kind: "day-waiting", revision: sim.network_version(), values }, [values.buffer]);
        break;
      }
      case "turn-lane-waits": {
        const values = sim.turn_lane_waits();
        reply({ kind: "turn-lane-waits", revision: sim.network_version(), values }, [
          values.buffer,
        ]);
        break;
      }
      case "probe-bus": {
        const { x, y, moving } = message;
        const [reason, atX, atY, existing, cost] = sim.bus_probe(x, y, new Uint32Array(moving)) as [
          string | null,
          number,
          number,
          boolean,
          number,
        ];
        reply({ kind: "bus-probe", x, y, reason, atX, atY, existing, cost });
        break;
      }
      case "probe-road": {
        const info = Array.from(sim.road_probe(message.command));
        reply({ kind: "road-probe", key: message.key, info });
        break;
      }
      case "inspect": {
        const { query } = message;
        const info =
          query.kind === "tile"
            ? sim.inspect(query.x, query.y)
            : query.kind === "road"
              ? sim.inspect_road(...query.ends)
              : sim.inspect_target(...query.target);
        const detail =
          info.length === 0
            ? []
            : [...sim.inspect_detail(info[0] ?? 0, info.at(-2) ?? 0, info.at(-1) ?? 0)];
        reply({ kind: "inspect", query, info: [...info], detail });
        break;
      }
      case "bulldoze-preview": {
        const { x0, y0, x1, y1 } = message;
        const info = [...sim.bulldoze_preview(x0, y0, x1, y1)];
        reply({ kind: "bulldoze-preview", x0, y0, x1, y1, info });
        break;
      }
      case "feedback": {
        const commands = sim.encode_log().buffer as ArrayBuffer;
        reply({ kind: "feedback", state: sim.feedback_state(), commands }, [commands]);
        break;
      }
      case "view":
        // 送るのはタイマーの側だけにして、1 周期に送る数を CHUNKS_PER_FRAME に抑える
        chunkSync.setView(message.visible, message.forgotten);
        layerSender.setView(message.visible, message.forgotten);
        setMoverView(sim, message.movers);
        break;
      case "dev-spawn-walks": {
        if (DEV_TOOLS) {
          const { from, to, count } = message;
          reply({
            kind: "dev-spawned",
            count: sim.spawn_dev_walks(from.x, from.y, to.x, to.y, count),
          });
        }
        break;
      }
    }
  } catch (error) {
    console.error(`操作を受け付けなかった：${String(error)}`);
    // 画面は返事を待っているので、失敗しても返す
    if (message.kind === "feedback") {
      reply({ kind: "feedback-error", message: String(error) });
    }
  }
});
