// テストの始まりの街を、コマンドの列から chizu-cli で作る。
// 画面の操作で街を作ると、確かめたいことの前の準備が長くなり、準備の失敗と見分けられない。

import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chizuCli } from "../scripts/cli.ts";

const REPO = fileURLToPath(new URL("../..", import.meta.url));
const SEED = "42";
// chizu-core の clock.rs の値
export const TICKS_PER_DAY = 7_200;
const GAME_SECONDS_PER_TICK = 12;

/** `chizu-cli agent act` に渡すコマンド。形は `chizu-cli agent --help` にある。 */
export type Command = { type: string } & Record<string, unknown>;

/** IndexedDB の `saves` に書く保存データのうち、枠と日時を除いたもの。 */
export type CitySave = {
  meta: {
    formatVersion: number;
    seed: string;
    tick: number;
    commandCount: number;
    day: number;
    secondOfDay: number;
    money: string;
    stateHash: string;
  };
  commands: number[];
};

/**
 * tick 0 でコマンドを適用し、ticks だけ進めた街の保存データを作る。
 * 1 つでも断られたら、テストの前提が崩れているので止める。記録は次の tick の頭で適用されるので、ticks は 1 以上にする。
 */
export function buildCity(commands: Command[], ticks: number): CitySave {
  const root = mkdtempSync(join(tmpdir(), "chizu-e2e-"));
  try {
    const dir = join(root, "city");
    chizuCli(["agent", "new", dir, SEED]);
    const acted: { results: { outcome: string; index: number }[] } = JSON.parse(
      chizuCli(["agent", "act", dir, "-"], JSON.stringify(commands)),
    );
    const refused = acted.results.filter((r) => r.outcome !== "Applied");
    if (refused.length > 0) {
      throw new Error(`街を作るコマンドが断られた：${JSON.stringify(refused)}`);
    }
    chizuCli(["agent", "advance", dir, String(ticks)]);
    const state: { tick: number; money: string; stateHash: string } = JSON.parse(
      readFileSync(join(dir, "state.json"), "utf8"),
    );
    return toSave(readFileSync(join(dir, "commands.rec")), { seed: SEED, ...state });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

/** リポジトリの中の記録のファイルを、種から tick まで再生した街の保存データを作る。 */
export function replayRecord(path: string, seed: string, tick: number): CitySave {
  const file = join(REPO, path);
  // 状態ハッシュが食い違う保存データは止まったまま開くので、正しい値を添える
  const stateHash = chizuCli([file, seed, String(tick)]).trim();
  return toSave(readFileSync(file), { seed, tick, money: "0", stateHash });
}

function toSave(
  rec: Buffer,
  state: { seed: string; tick: number; money: string; stateHash: string },
): CitySave {
  return {
    meta: {
      // 記録の先頭は b"CHIZUREC"、版 u32、件数 u64 である（crates/chizu-core/src/record.rs）
      formatVersion: rec.readUInt32LE(8),
      seed: state.seed,
      tick: state.tick,
      commandCount: Number(rec.readBigUInt64LE(12)),
      day: Math.floor(state.tick / TICKS_PER_DAY),
      secondOfDay: (state.tick % TICKS_PER_DAY) * GAME_SECONDS_PER_TICK,
      money: state.money,
      stateHash: state.stateHash,
    },
    commands: [...rec],
  };
}
