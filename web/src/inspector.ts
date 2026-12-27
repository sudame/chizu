// 「見る」の道具で押した建物や施設の様子を出す小さなパネル。DOM に触るのは setupInspector だけで、
// 数の読み方と文言は Vitest で確かめられる。

import { formatFee, PendingFee } from "./finance.ts";
import { BUS_ID, lineName } from "./map/lines.ts";
import { landmarkEarnings, PARK_RADIUS } from "./map/tools.ts";
import {
  type InspectQuery,
  type InspectTarget,
  isPark,
  isParking,
  SERVICE_NAMES,
  type ServiceName,
  type ZoneName,
} from "./protocol/messages.ts";
import { PUBLIC_SERVICES } from "./public-services.ts";

/** chizu-wasm の inspect が返す数の個数。 */
export const INSPECT_LENGTH = 34 + PUBLIC_SERVICES.length;

/** 駅の欄に並べる、止まる路線の数の上限。chizu-wasm の inspect::STATION_LINES と同じ。 */
export const STATION_LINES = 10;

/** 駅の欄の、歩いて着いた人の数の位置。止まる路線の並びのあとに、駅まで歩いた時間の平均と、見積もりとのずれ、徒歩圏に職場のある住民の数が続く。 */
const WALK_AT = 8 + STATION_LINES;

/** 幸福度とその要素の満点。chizu-core の HAPPINESS_MAX と同じ。 */
export const HAPPINESS_MAX = 100;

/** 住宅の住民の様子。 */
export type ResidentsInfo = {
  count: number;
  happiness: number;
  commute: number;
  services: number;
  parking: number;
  wealth: number;
  /** 通勤の所要時間の平均（時計の秒）。職場のある住民がいなければ null。 */
  commuteSeconds: number | null;
};

/** 建物の場所の環境。どれも 0〜100 で、`score` は騒音と汚染が下げ、緑が上げる。 */
export type EnvironmentInfo = { score: number; noise: number; pollution: number; green: number };

/** 住宅の車を置く枠の様子。 */
export type CarPlacesInfo = {
  /** 自宅の枠の数。建物の駐車場の台数である。 */
  homeSpaces: number;
  /** 自宅の枠を持つ世帯の数。 */
  home: number;
  /** 共同の駐車場の枠を借りている世帯の数。 */
  shared: number;
  /** 車を持つ世帯のうち、枠を持たない世帯の数。車を持てない。 */
  none: number;
};

/** 建物の駐車場の台数と、いま停めてある台数。 */
export type LotInfo = {
  /** 平面の台数。 */
  surface: number;
  /** 建物の中の台数。 */
  indoor: number;
  surfaceParked: number;
  indoorParked: number;
};

export type BuildingView = {
  kind: "building";
  /** 押したものの識別子。以後はマスでなくこれで引く。 */
  target: InspectTarget;
  /** 区画の種類。低密度の住宅は ResidentialLow で、高密度の住宅（Residential）と分かれる。 */
  zone: Exclude<ZoneName, "Clear">;
  level: number;
  power: boolean;
  water: boolean;
  /** 住宅なら世帯の上限、職場なら職場の上限。 */
  capacity: number;
  /** 住宅なら住んでいる世帯の数、職場なら働いている人の数。 */
  occupied: number;
  /** 住宅のときだけ。住民がいなければ null。 */
  residents: ResidentsInfo | null;
  /** 住宅のときだけ。 */
  carPlaces: CarPlacesInfo | null;
  /** 建物の場所の環境。 */
  environment: EnvironmentInfo;
  /** 住宅のときだけ。公共サービスごとの届き方の質（0〜100）。並びは PUBLIC_SERVICES と同じ。 */
  publicQuality: number[] | null;
  /** 次の段階に上がるのに要る、住む人の幸福度。住宅でないか、上がりきっていれば null。 */
  nextLevelHappiness: number | null;
  /** 地価（0〜100）と、地価と一軒家の上乗せで決まる稼ぎの割合（%）。工業の稼ぎは地価によらないので null になる。 */
  land: { value: number; earnings: number | null };
  /** 家賃で下がる暮らし向きの点。住宅でなければ null。 */
  rent: number | null;
  /** 荷が着くまでの時間（時計の秒）と、荷の遅れで減る売り上げの割合（%）。荷の着いた工場と店だけで、ほかは null。 */
  haul: { seconds: number; loss: number } | null;
  lot: LotInfo;
};

/** 共同の駐車場の埋まり具合。 */
export type ParkingView = {
  /** 台数。 */
  spaces: number;
  /** 世帯に貸した枠の数。 */
  rented: number;
  /** 停まっている台数。借りた世帯の車と外来の車の和。 */
  parked: number;
  /** 外来の車が停まっているか、向かっていて押さえている台数。 */
  visitors: number;
  /** 借りた枠 1 つあたりの 1 日の料金。 */
  fee: number;
  /** 街の料金でなく、自分の料金を決めているか。 */
  ownFee: boolean;
  maxFee: number;
};

export type FacilityView = {
  kind: "facility";
  target: InspectTarget;
  service: ServiceName;
  /** 電気か水道の供給量。共同の駐車場は 0。 */
  capacity: number;
  upkeepPerDay: number;
  /** 共同の駐車場のときだけ。 */
  parking: ParkingView | null;
  /** 改良できる施設（発電所と浄水場）のときだけ。 */
  upgrade: UpgradeView | null;
  /** 公共サービスの施設のときだけ。 */
  public: PublicView | null;
};

/** 公共サービスの施設の受け持ち。 */
export type PublicView = {
  /** 受け持っている住民の数と、受け持てる住民の数。 */
  served: number;
  capacity: number;
  /** 届く範囲（道のりのマス）。 */
  reach: number;
};

/** 施設の段と、次の段。 */
export type UpgradeView = {
  level: number;
  /** 上げきっていれば null。 */
  next: {
    cost: number;
    capacity: number;
    upkeepPerDay: number;
    /** 騒音と汚染の、段 1 に対する割合（%）。 */
    emissionPercent: number;
    /** 上げられるようになる人口。もう上げられるなら 0。 */
    population: number;
  } | null;
};

/** 駅の様子。待っている人、乗り降りの数、徒歩圏の世帯、止まる路線。 */
export type StationView = {
  kind: "station";
  target: InspectTarget;
  waiting: number;
  /** 直近 24 時間に乗った人と降りた人。 */
  boarded: number;
  alighted: number;
  /** 出入口の徒歩圏の世帯の数。出入口（道路に面した端）がなければ null。 */
  households: number | null;
  /** そのうち車を持てない世帯の数。 */
  carless: number;
  /** 職場が出入口の徒歩圏にある住民の数。降りる側の駅として使われる見込みの大きさ。出入口がなければ 0。 */
  workers: number;
  /** 待っている人のうち直前の列車に乗り損ねた人と、直近 24 時間に乗り損ねた人の数。 */
  missed: number;
  missedDay: number;
  /** 駅に止まる路線の添え字。 */
  lines: number[];
  /** 始まりからこの駅まで歩いて着いた人。 */
  walkedIn: number;
  /** その人たちが駅まで歩いた時間の平均（時計の秒）。歩いて着いた人がいなければ null。 */
  walkSeconds: number | null;
  /** 歩いた時間の平均から、手段を選んだときの見積もりの平均を引いた値（時計の秒）。正なら見積もりより長く歩いた。 */
  walkGapSeconds: number | null;
};

/** 道路の区間の様子。時間帯ごとの交通量と行き先は inspect-road.ts が読む。 */
export type RoadView = {
  kind: "road";
  target: InspectTarget;
  /** 道路の種類の名前。 */
  name: string;
  highway: boolean;
  /** いまの混み具合。0（空いている）〜3（詰まっている）。 */
  congestion: number;
};

export type InspectView = BuildingView | FacilityView | StationView | RoadView;

/** 道路の種類の番号（chizu-core の RoadKind）ごとの名前。0 は高速道路。 */
const ROAD_NAMES = ["高速道路", "小さな道路", "中くらいの道路", "大きな道路", "バス通り"];
const CONGESTION_NAMES = ["空いている", "やや混んでいる", "混んでいる", "詰まっている"];

const ZONES: Record<number, BuildingView["zone"]> = {
  1: "Residential",
  2: "Commercial",
  3: "Industrial",
  4: "Office",
  5: "ResidentialLow",
};

/** 住宅（高密度でも低密度でも）か。 */
const isHome = (zone: BuildingView["zone"]) => zone === "Residential" || zone === "ResidentialLow";
const SERVICES: Record<number, ServiceName> = Object.fromEntries(
  SERVICE_NAMES.map((name, i) => [i + 1, name]),
);

/** chizu-wasm の inspect の数を読む。何もなければ（空の配列なら）null。読めない形でも null。 */
export function parseInspect(numbers: ArrayLike<number>): InspectView | null {
  if (numbers.length !== INSPECT_LENGTH) {
    return null;
  }
  const at = (i: number) => numbers[i] ?? -1;
  const target: InspectTarget = [at(0), at(INSPECT_LENGTH - 2), at(INSPECT_LENGTH - 1)];
  if (at(0) === 4) {
    const name = ROAD_NAMES[at(1)];
    return name === undefined
      ? null
      : { kind: "road", target, name, highway: at(1) === 0, congestion: at(2) };
  }
  if (at(0) === 3) {
    const count = Math.min(Math.max(at(7), 0), STATION_LINES);
    return {
      kind: "station",
      target,
      waiting: at(1),
      boarded: at(2),
      alighted: at(3),
      households: at(4) >= 0 ? at(4) : null,
      carless: Math.max(at(5), 0),
      workers: Math.max(at(WALK_AT + 3), 0),
      missed: Math.max(at(6), 0),
      missedDay: Math.max(at(WALK_AT + 4), 0),
      lines: Array.from({ length: count }, (_, i) => at(8 + i)),
      walkedIn: Math.max(at(WALK_AT), 0),
      walkSeconds: at(WALK_AT) > 0 ? at(WALK_AT + 1) : null,
      walkGapSeconds: at(WALK_AT) > 0 ? at(WALK_AT + 2) : null,
    };
  }
  if (at(0) === 2) {
    const service = SERVICES[at(1)];
    if (service === undefined) {
      return null;
    }
    return {
      kind: "facility",
      target,
      service,
      capacity: at(2),
      upkeepPerDay: at(3),
      parking:
        at(4) >= 0
          ? {
              spaces: at(4),
              rented: at(5),
              parked: at(6),
              visitors: at(7),
              fee: at(14),
              ownFee: at(15) === 1,
              maxFee: at(16),
            }
          : null,
      public: at(18) > 0 ? { served: at(17), capacity: at(18), reach: at(19) } : null,
      upgrade:
        at(8) >= 1
          ? {
              level: at(8),
              next:
                at(9) >= 0
                  ? {
                      cost: at(9),
                      capacity: at(10),
                      upkeepPerDay: at(11),
                      emissionPercent: at(12),
                      population: at(13),
                    }
                  : null,
            }
          : null,
    };
  }
  const zone = ZONES[at(1)];
  if (at(0) !== 1 || zone === undefined) {
    return null;
  }
  const residents = isHome(zone) && at(7) > 0;
  return {
    kind: "building",
    target,
    zone,
    level: at(2),
    power: at(3) === 1,
    water: at(4) === 1,
    capacity: at(5),
    occupied: at(6),
    residents: residents
      ? {
          count: at(7),
          happiness: at(8),
          commute: at(9),
          services: at(10),
          parking: at(17),
          wealth: at(11),
          commuteSeconds: at(12) >= 0 ? at(12) : null,
        }
      : null,
    carPlaces:
      isHome(zone) && at(13) >= 0
        ? { homeSpaces: at(13), home: at(14), shared: at(15), none: at(16) }
        : null,
    environment: { score: at(22), noise: at(23), pollution: at(24), green: at(25) },
    publicQuality: isHome(zone) ? PUBLIC_SERVICES.map((_, i) => Math.max(at(26 + i), 0)) : null,
    nextLevelHappiness:
      at(26 + PUBLIC_SERVICES.length) >= 0 ? at(26 + PUBLIC_SERVICES.length) : null,
    land: {
      value: at(27 + PUBLIC_SERVICES.length),
      earnings: at(28 + PUBLIC_SERVICES.length) >= 0 ? at(28 + PUBLIC_SERVICES.length) : null,
    },
    rent: at(29 + PUBLIC_SERVICES.length) >= 0 ? at(29 + PUBLIC_SERVICES.length) : null,
    haul:
      at(30 + PUBLIC_SERVICES.length) >= 0
        ? { seconds: at(30 + PUBLIC_SERVICES.length), loss: at(31 + PUBLIC_SERVICES.length) }
        : null,
    lot: {
      surface: Math.max(at(18), 0),
      indoor: Math.max(at(19), 0),
      surfaceParked: Math.max(at(20), 0),
      indoorParked: Math.max(at(21), 0),
    },
  };
}

const ZONE_LABEL: Record<BuildingView["zone"], string> = {
  Residential: "住宅（高密度）",
  ResidentialLow: "住宅（低密度）",
  Commercial: "商業",
  Industrial: "工業",
  Office: "オフィス",
};
const SERVICE_LABEL: Record<ServiceName, string> = {
  PowerPlant: "発電所",
  WaterPump: "浄水場",
  ParkingLot: "平面の駐車場",
  ParkingGarage: "駐車場ビル",
  Station: "駅",
  SmallPark: "小さな公園",
  LargePark: "大きな公園",
  Clinic: "診療所",
  Hospital: "病院",
  Landfill: "埋立地",
  Incinerator: "清掃工場",
  SmallSchool: "小さな学校",
  LargeSchool: "大きな学校",
  FireHouse: "消防分署",
  FireStation: "消防署",
  PoliceBox: "交番",
  PoliceStation: "警察署",
  BotanicalGarden: "植物園",
  ObservationTower: "展望タワー",
  University: "大学",
  ExhibitionHall: "見本市会場",
};

const n = (v: number) => v.toLocaleString("ja-JP");

/** 通勤の所要時間。1 分に満たなければ秒、そのあとは分で丸める。 */
export function formatDuration(seconds: number): string {
  return seconds < 60 ? `${n(seconds)} 秒` : `約 ${n(Math.round(seconds / 60))} 分`;
}

/** パネルの 1 行。 */
export type InspectRow = { label: string; value: string };

export type InspectText = { title: string; rows: InspectRow[] };

/** 工場と店の、荷が着くまでの時間。遅れて売り上げが減っていれば、その割合も添える。 */
function haulRows(haul: { seconds: number; loss: number } | null): InspectRow[] {
  if (haul === null) {
    return [];
  }
  const lost = haul.loss > 0 ? `（売り上げ −${haul.loss}%）` : "";
  return [{ label: "荷が着くまで", value: `${formatDuration(haul.seconds)}${lost}` }];
}

const reach = (ok: boolean) => (ok ? "届いている" : "届いていない");

/** 見積もりとのずれを「ほぼ同じ」とみなす幅（時計の秒）。 */
const WALK_GAP_EVEN = 30;

/**
 * 駅まで歩いた時間の平均と、見積もりとのずれ。見積もりより大きく長いなら、駅の出入口から歩道の網へ出る道が
 * 遠回りか、横断歩道や信号で待っている。
 */
function walkText(view: StationView): string {
  if (view.walkSeconds === null || view.walkGapSeconds === null) {
    return "まだ歩いて来た人がいない";
  }
  const gap = view.walkGapSeconds;
  const note =
    Math.abs(gap) < WALK_GAP_EVEN
      ? "見積もりとほぼ同じ"
      : `見積もりより${formatDuration(Math.abs(gap))}${gap > 0 ? "長い" : "短い"}`;
  return `${formatDuration(view.walkSeconds)}（${note}）`;
}

/** 建物の駐車場の行。平面と建物の中は、両方あるときだけ分けて出す。 */
function lotRows(label: string, lot: LotInfo): InspectRow[] {
  const cars = (parked: number, spaces: number) => `${n(parked)} / ${n(spaces)} 台`;
  const spaces = lot.surface + lot.indoor;
  if (spaces === 0) {
    return [{ label, value: "なし" }];
  }
  const total = cars(lot.surfaceParked + lot.indoorParked, spaces);
  if (lot.surface === 0 || lot.indoor === 0) {
    return [{ label, value: `${total}（${lot.indoor === 0 ? "平面" : "建物の中"}）` }];
  }
  return [
    { label, value: total },
    { label: "　平面", value: cars(lot.surfaceParked, lot.surface) },
    { label: "　建物の中", value: cars(lot.indoorParked, lot.indoor) },
  ];
}

/** パネルに出す題と行。 */
export function describeInspect(view: InspectView): InspectText {
  if (view.kind === "road") {
    return {
      title: view.name,
      rows: [{ label: "いまの混み具合", value: CONGESTION_NAMES[view.congestion] ?? "" }],
    };
  }
  if (view.kind === "station") {
    const rows: InspectRow[] = [
      { label: "待っている人", value: `${n(view.waiting)} 人` },
      {
        label: "徒歩圏の世帯",
        value:
          view.households === null
            ? "道路に面していないので、歩いて来られない"
            : `${n(view.households)} 世帯（車を持てない ${n(view.carless)}）`,
      },
      {
        label: "徒歩圏の職場の住民",
        value: view.households === null ? "道路に面していない" : `${n(view.workers)} 人`,
      },
      { label: "駅まで歩いた時間", value: walkText(view) },
      {
        label: "止まる路線",
        value: view.lines.length === 0 ? "なし" : view.lines.map((l) => lineName(l)).join("、"),
      },
    ];
    if (view.missed > 0) {
      rows.push({ label: "乗り損ねた人", value: `${n(view.missed)} 人` });
    }
    return { title: view.target[1] >= BUS_ID ? "バス停" : SERVICE_LABEL.Station, rows };
  }
  if (view.kind === "facility") {
    const upkeep = { label: "維持費", value: `${n(view.upkeepPerDay)} / 日` };
    if (isParking(view.service) && view.parking !== null) {
      const p = view.parking;
      // 供給量は電気と水道の施設の欄で、駐車場には出さない
      return {
        title: SERVICE_LABEL[view.service],
        rows: [
          { label: "台数", value: `${n(p.spaces)} 台` },
          { label: "貸した枠", value: `${n(p.rented)} / ${n(p.spaces)}` },
          { label: "停まっている", value: `${n(p.parked)} 台` },
          { label: "外来の車", value: `${n(p.visitors)} 台` },
          upkeep,
        ],
      };
    }
    if (isPark(view.service)) {
      return {
        title: SERVICE_LABEL[view.service],
        rows: [{ label: "緑の届く範囲", value: `${PARK_RADIUS[view.service]} マス` }, upkeep],
      };
    }
    const earnings = landmarkEarnings(view.service);
    if (earnings !== null) {
      return {
        title: SERVICE_LABEL[view.service],
        rows: [{ label: earnings.label, value: `街じゅうで ${earnings.times} 倍` }, upkeep],
      };
    }
    if (view.public !== null) {
      const p = view.public;
      return {
        title: SERVICE_LABEL[view.service],
        rows: [
          { label: "受け持つ住民", value: `${n(p.served)} / ${n(p.capacity)} 人` },
          { label: "届く範囲", value: `道のり ${n(p.reach)} マス` },
          upkeep,
        ],
      };
    }
    const level = view.upgrade === null ? "" : `（段 ${view.upgrade.level}）`;
    return {
      title: `${SERVICE_LABEL[view.service]}${level}`,
      rows: [{ label: "供給量", value: n(view.capacity) }, upkeep],
    };
  }
  const supply = [
    { label: "電気", value: reach(view.power) },
    { label: "水道", value: reach(view.water) },
  ];
  if (!isHome(view.zone)) {
    return {
      title: `${ZONE_LABEL[view.zone]}の職場（段階 ${view.level}）`,
      rows: [
        { label: "働く人", value: `${n(view.occupied)} / ${n(view.capacity)} 人` },
        ...supply,
        ...haulRows(view.haul),
        ...lotRows("駐車場", view.lot),
      ],
    };
  }
  const rows: InspectRow[] = [
    { label: "世帯", value: `${n(view.occupied)} / ${n(view.capacity)}` },
    { label: "住民", value: `${n(view.residents?.count ?? 0)} 人` },
  ];
  const r = view.residents;
  if (r !== null) {
    rows.push(
      { label: "幸福度", value: `${r.happiness} / ${HAPPINESS_MAX}` },
      { label: "　通勤", value: String(r.commute) },
      { label: "　生活サービス", value: String(r.services) },
      { label: "　駐車場", value: String(r.parking) },
      { label: "　暮らし向き", value: String(r.wealth) },
    );
  }
  if (view.nextLevelHappiness !== null) {
    rows.push({
      label: `段階 ${view.level + 1} に育つ幸福度`,
      value: `${view.nextLevelHappiness} 以上`,
    });
  }
  rows.push(...supply);
  // 住民のいない家は受け持たれないので、届き方を出さない
  if (r !== null && view.publicQuality !== null) {
    rows.push(
      ...view.publicQuality.map((q, i) => ({
        label: `${PUBLIC_SERVICES[i]?.label}の届き方`,
        value: `${q} / ${HAPPINESS_MAX}`,
      })),
    );
  }
  if (r !== null && r.commuteSeconds !== null) {
    rows.push({ label: "通勤の所要時間", value: formatDuration(r.commuteSeconds) });
  }
  const e = view.environment;
  rows.push(
    { label: "環境", value: `${e.score} / ${HAPPINESS_MAX}` },
    { label: "　騒音・汚染・緑", value: `${e.noise}・${e.pollution}・${e.green}` },
    {
      label: "地価",
      value:
        view.land.earnings === null
          ? `${view.land.value} / ${HAPPINESS_MAX}`
          : `${view.land.value} / ${HAPPINESS_MAX}（稼ぎ ${view.land.earnings}%）`,
    },
  );
  if (view.rent !== null && view.rent > 0) {
    rows.push({ label: "　家賃", value: `暮らし向き −${view.rent}` });
  }
  const c = view.carPlaces;
  if (c !== null) {
    // 枠がなくても困らない世帯。自宅の枠に入っている世帯は、車を持たなくても上の行に数える
    const notOwning = Math.max(view.occupied - c.home - c.shared - c.none, 0);
    rows.push(
      ...lotRows("駐車場（住民だけ）", view.lot),
      { label: "　自宅の枠の世帯", value: `${n(c.home)} 世帯` },
      { label: "　借りている世帯", value: `${n(c.shared)} 世帯` },
      { label: "　車を持てない世帯", value: `${n(c.none)} 世帯` },
      { label: "　車を持たない世帯", value: `${n(notOwning)} 世帯` },
    );
  }
  const density = view.zone === "ResidentialLow" ? "低密度" : "高密度";
  return { title: `住宅（${density}、段階 ${view.level}）`, rows };
}

/** 施設の欄の下に出す、改良の説明とボタン。command が null なら押せない。 */
export type UpgradeOffer = {
  /** 絵に添える説明の文と、ボタンの読み上げの文。 */
  note: string;
  button: string;
  service: FacilityView["service"];
  /** 改良したあとの段。 */
  level: number;
  /** いまの値と、改良したあとの値。 */
  capacity: [number, number];
  upkeepPerDay: [number, number];
  /** はじめの段と比べて、騒音と汚染が減る割合（%）。 */
  cleaner: number;
  cost: number;
  /** 改良できるようになる人口。足りていれば 0。 */
  population: number;
  command: { kind: "UpgradeFacility"; x: number; y: number; level: number } | null;
};

/** 改良できない種類の施設と、上げきった施設では null。 */
export function upgradeOffer(view: InspectView | null): UpgradeOffer | null {
  if (view?.kind !== "facility" || view.upgrade === null || view.upgrade.next === null) {
    return null;
  }
  const { level, next } = view.upgrade;
  const cleaner = Math.max(0, 100 - next.emissionPercent);
  const cleanerNote = cleaner > 0 ? `。騒音と汚染が ${cleaner}% 減る` : "";
  const locked = next.population > 0;
  return {
    note: `段 ${level + 1}：供給量 ${n(next.capacity)}、維持費 ${n(next.upkeepPerDay)} / 日${cleanerNote}`,
    button: locked
      ? `人口 ${n(next.population)} 人で改良できる`
      : `${n(next.cost)} で段 ${level + 1} に改良する`,
    service: view.service,
    level: level + 1,
    capacity: [view.capacity, next.capacity],
    upkeepPerDay: [view.upkeepPerDay, next.upkeepPerDay],
    cleaner,
    cost: next.cost,
    population: next.population,
    command: locked
      ? null
      : { kind: "UpgradeFacility", x: view.target[1], y: view.target[2], level: level + 1 },
  };
}

/** 駐車場 1 つの料金を変えるコマンド。fee が null なら街の料金に従わせる。 */
export function lotFeeCommand(target: InspectTarget, fee: number | null) {
  return {
    kind: "SetLotFee" as const,
    x: target[1],
    y: target[2],
    own: fee !== null,
    fee: fee ?? 0,
  };
}

/** 駐車場の欄に出す料金。 */
export const lotFeeText = (fee: number, own: boolean) =>
  `${formatFee(fee)}${own ? "" : "（街の料金）"}`;

/**
 * 改良のボタンを押したあと、次に押せるまで休ませる時間（ミリ秒）。改良するとボタンはすぐ次の段のものに替わるので、
 * 続けて押した 2 回目が、費用の高い次の段まで進めてしまわないようにする。
 */
export const UPGRADE_REST_MS = 1000;

/** 2 つの問い合わせが同じか。 */
export function sameQuery(a: InspectQuery, b: InspectQuery): boolean {
  if (a.kind === "tile" && b.kind === "tile") {
    return a.x === b.x && a.y === b.y;
  }
  if (a.kind === "road" && b.kind === "road") {
    return a.ends.every((v, i) => v === b.ends[i]);
  }
  if (a.kind === "target" && b.kind === "target") {
    return a.target.every((v, i) => v === b.target[i]);
  }
  return false;
}

/** 答えを受けた結果。stale なら捨てる。そうでなければ、次の問い合わせ（null なら閉じる）と出す中身を返す。 */
export type InspectOutcome =
  | { stale: true }
  | { stale: false; query: InspectQuery | null; view: InspectView | null };

/**
 * 答えが、いま出している（または待っている）問い合わせへのものかを見分けて受ける。
 * 押し直したあとに届いた前の答えは捨てる。マスで押した最初の答えが届いたら、以後は識別子で引く。
 * 答えが空（押したものが消えた）なら閉じる。
 */
export function applyInspectReply(
  current: InspectQuery | null,
  replied: InspectQuery,
  info: ArrayLike<number>,
): InspectOutcome {
  if (current === null || !sameQuery(current, replied)) {
    return { stale: true };
  }
  const view = parseInspect(info);
  if (view === null) {
    return { stale: false, query: null, view: null };
  }
  return { stale: false, query: { kind: "target", target: view.target }, view };
}

export type Inspector = {
  /** 届いた様子で書き直す。null ならパネルを閉じる。 */
  show: (view: InspectView | null) => void;
  close: () => void;
};

/**
 * パネルの中身を作る。改良の説明とボタンの絵は draw が HTML で返す。閉じるボタンを押したら onClose を、改良か料金のボタンを押したら、そのコマンドで onCommand を呼ぶ。
 * 行の要素は題が変わるか行の並びが変わるときだけ作り直し、そのほかは値が変わった文だけ書き換える。
 * 読み上げ（aria-live）は題に付け、パネルを開いたときと題が変わったときだけ読まれるようにする。
 */
export function setupInspector(
  panel: HTMLElement,
  onClose: () => void,
  onCommand: (
    command: NonNullable<UpgradeOffer["command"]> | ReturnType<typeof lotFeeCommand>,
  ) => void,
  draw: (offer: UpgradeOffer) => { note: string; button: string },
): Inspector {
  const title = panel.querySelector<HTMLElement>("[data-inspector-title]");
  const list = panel.querySelector<HTMLElement>("[data-inspector-rows]");
  const closeButton = panel.querySelector<HTMLButtonElement>("[data-inspector-close]");
  const upgrade = panel.querySelector<HTMLElement>("[data-inspector-upgrade]");
  const upgradeNote = upgrade?.querySelector<HTMLElement>("p") ?? null;
  const upgradeButton = upgrade?.querySelector<HTMLButtonElement>("button") ?? null;
  const feeBox = panel.querySelector<HTMLElement>("[data-inspector-fee]");
  const feeValue = panel.querySelector<HTMLElement>("[data-lot-fee-value]");
  const feeReset = panel.querySelector<HTMLButtonElement>("[data-lot-fee-reset]");
  if (
    title === null ||
    list === null ||
    closeButton === null ||
    upgrade === null ||
    upgradeNote === null ||
    upgradeButton === null ||
    feeBox === null ||
    feeValue === null ||
    feeReset === null
  ) {
    throw new Error("建物のパネルの要素が足りない");
  }
  let labels: string[] = [];
  let values: HTMLElement[] = [];
  let offer: UpgradeOffer | null = null;
  let restUntil = 0;
  let drawn = "";
  const showOffer = (next: UpgradeOffer | null) => {
    offer = next;
    upgrade.hidden = next === null;
    upgradeButton.disabled = next === null || next.command === null || Date.now() < restUntil;
    if (next === null) {
      return;
    }
    // 中身が同じあいだは書き換えず、押している途中のボタンの絵を差し替えない
    const { note, button } = draw(next);
    if (drawn !== note + button) {
      drawn = note + button;
      upgradeNote.innerHTML = note;
      upgradeButton.innerHTML = button;
      upgradeNote.title = next.note;
      upgradeButton.title = next.button;
      upgradeButton.setAttribute("aria-label", next.button);
    }
  };
  upgradeButton.addEventListener("click", () => {
    if (offer !== null && offer.command !== null && Date.now() >= restUntil) {
      restUntil = Date.now() + UPGRADE_REST_MS;
      upgradeButton.disabled = true;
      onCommand(offer.command);
    }
  });
  // 押した先の料金は、中核が反映した答えが届くまで覚えておく。別の駐車場を開いたら忘れる
  const pendingFee = new PendingFee();
  let lot: { target: InspectTarget; parking: ParkingView } | null = null;
  const showFee = (view: InspectView | null) => {
    const next =
      view?.kind === "facility" && view.parking !== null
        ? { target: view.target, parking: view.parking }
        : null;
    if (next === null || lot === null || next.target.some((v, i) => v !== lot?.target[i])) {
      pendingFee.reject();
    }
    lot = next;
    feeBox.hidden = next === null;
    if (next === null) {
      return;
    }
    const { fee, ownFee } = next.parking;
    // 街の料金と同じ額を自分の料金に決めたときも、反映されるまで待つ
    if (ownFee) {
      pendingFee.receive(fee);
    }
    const shown = pendingFee.shown(fee);
    const text = lotFeeText(shown, ownFee || shown !== fee);
    if (feeValue.textContent !== text) {
      feeValue.textContent = text;
    }
    feeReset.disabled = !ownFee;
  };
  for (const button of feeBox.querySelectorAll<HTMLButtonElement>("[data-lot-fee]")) {
    button.addEventListener("click", () => {
      if (lot === null) {
        return;
      }
      const direction = button.dataset.lotFee === "1" ? 1 : -1;
      const next = pendingFee.press(direction, lot.parking.fee, lot.parking.maxFee);
      if (next !== null) {
        feeValue.textContent = lotFeeText(next, true);
        onCommand(lotFeeCommand(lot.target, next));
      }
    });
  }
  feeReset.addEventListener("click", () => {
    if (lot !== null) {
      pendingFee.reject();
      onCommand(lotFeeCommand(lot.target, null));
    }
  });
  const close = () => {
    showOffer(null);
    showFee(null);
    panel.hidden = true;
    title.textContent = "";
    list.replaceChildren();
    labels = [];
    values = [];
  };
  closeButton.addEventListener("click", () => {
    close();
    onClose();
  });
  return {
    close,
    show(view) {
      if (view === null) {
        close();
        return;
      }
      const text = describeInspect(view);
      if (title.textContent !== text.title) {
        title.textContent = text.title;
      }
      const next = text.rows.map((r) => r.label);
      if (next.length !== labels.length || next.some((l, i) => l !== labels[i])) {
        values = [];
        list.replaceChildren(
          ...text.rows.flatMap(({ label }) => {
            const dt = document.createElement("dt");
            dt.textContent = label;
            const dd = document.createElement("dd");
            values.push(dd);
            return [dt, dd];
          }),
        );
        labels = next;
      }
      text.rows.forEach(({ value }, i) => {
        const dd = values[i];
        if (dd !== undefined && dd.textContent !== value) {
          dd.textContent = value;
        }
      });
      showOffer(upgradeOffer(view));
      showFee(view);
      panel.hidden = false;
      // test:wasm が読む
      panel.dataset.title = text.title;
    },
  };
}
