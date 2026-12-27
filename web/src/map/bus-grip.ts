// バスの道具で、停留所をつまんで動かし、路線の途中をつまんで停留所を足し、捨てる所へ落として抜く操作。

import type { CommandMessage } from "../protocol/messages.ts";
import type { BusLineInfo } from "./bus.ts";
import type { LineRef } from "./line-tool.ts";
import { lineColorCode } from "./lines.ts";
import type { Tile } from "./roads.ts";

/** つまんだものを置いたときに、となりの停留所とつなぐ線。 */
export type GripLink = { from: Tile; color: string };

type GripPlace = {
  /** つまんだマス。 */
  at: Tile;
  links: GripLink[];
  /** 路線がもう停まるので、置けないマス。 */
  taken: Tile[];
};

export type BusGrip = GripPlace &
  (
    | {
        kind: "move";
        stop: LineRef;
        /** 抜いても、どの路線にも停留所が 2 つ残るか。 */
        removable: boolean;
      }
    | { kind: "insert"; line: LineRef; after: number }
  );

const same = (a: Tile, b: Tile) => a.x === b.x && a.y === b.y;

/** 停留所 `i` の、路線の上でとなりの停留所。 */
function neighbors(line: BusLineInfo, i: number): Tile[] {
  const n = line.calls.length;
  const around = line.looped ? [(i + n - 1) % n, (i + 1) % n] : [i - 1, i + 1];
  return around.flatMap((k) => line.calls[k]?.at ?? []);
}

/** 停留所 `stop` をつまむ。どの路線も停まらなければ null。 */
export function gripStop(lines: readonly BusLineInfo[], stop: LineRef): BusGrip | null {
  const links: GripLink[] = [];
  const taken: Tile[] = [];
  let at: Tile | null = null;
  let removable = true;
  for (const line of lines) {
    const i = line.calls.findIndex(
      (c) => c.index === stop.index && c.generation === stop.generation,
    );
    const call = line.calls[i];
    if (call === undefined) {
      continue;
    }
    at = call.at;
    removable &&= line.calls.length > 2;
    const color = lineColorCode(line.index);
    links.push(...neighbors(line, i).map((from) => ({ from, color })));
    taken.push(...line.calls.filter((c) => c !== call).map((c) => c.at));
  }
  if (at === null) {
    return null;
  }
  const { index, generation } = stop;
  return { kind: "move", stop: { index, generation }, at, links, taken, removable };
}

export type InsertHandle = { line: BusLineInfo; after: number; at: Tile };

/** 路線の途中をつまめる所。となりの停留所が `gap` マスより近い区間には出さない。 */
export function insertHandles(lines: readonly BusLineInfo[], gap: number): InsertHandle[] {
  return lines.flatMap((line) =>
    line.calls.flatMap(({ at, middle }, after) => {
      const next = line.calls[(after + 1) % line.calls.length]?.at ?? at;
      const near = Math.hypot(next.x - at.x, next.y - at.y) < gap;
      return middle === null || near ? [] : [{ line, after, at: middle }];
    }),
  );
}

/**
 * マスより細かい位置 `point` でつまめるもの。停留所は `lines` のどれでも、途中は `handles` だけをつまめる。
 * 停留所が近くにあれば、途中より先に選ぶ。
 */
export function pickBusGrip(
  lines: readonly BusLineInfo[],
  handles: readonly InsertHandle[],
  point: { x: number; y: number },
  reach: number,
): BusGrip | null {
  const nearest = <T extends { at: Tile }>(list: readonly T[]): T | null => {
    let best: { far: number; item: T } | null = null;
    for (const item of list) {
      const far = Math.hypot(item.at.x + 0.5 - point.x, item.at.y + 0.5 - point.y);
      if (far <= reach && (best === null || far < best.far)) {
        best = { far, item };
      }
    }
    return best?.item ?? null;
  };
  const stop = nearest(lines.flatMap((l) => l.calls));
  if (stop !== null) {
    return gripStop(lines, stop);
  }
  const handle = nearest(handles);
  if (handle === null) {
    return null;
  }
  const { line, after, at } = handle;
  const ends = [line.calls[after], line.calls[(after + 1) % line.calls.length]];
  const color = lineColorCode(line.index);
  return {
    kind: "insert",
    line: { index: line.index, generation: line.generation },
    after,
    at,
    links: ends.flatMap((c) => (c === undefined ? [] : [{ from: c.at, color }])),
    taken: line.calls.map((c) => c.at),
  };
}

export const TAKEN_REASON = "バスがもう停まる";

/** つまんだものを `to` で離したときのコマンド。動いていないか、置けなければ null。 */
export function dropCommand(grip: BusGrip, to: Tile): CommandMessage | null {
  if (same(grip.at, to) || grip.taken.some((t) => same(t, to))) {
    return null;
  }
  const at = { atX: to.x, atY: to.y };
  return grip.kind === "move"
    ? {
        kind: "MoveBusStop",
        stopIndex: grip.stop.index,
        stopGeneration: grip.stop.generation,
        ...at,
      }
    : {
        kind: "InsertBusStop",
        lineIndex: grip.line.index,
        lineGeneration: grip.line.generation,
        afterIndex: grip.after,
        ...at,
      };
}

/** 捨てる所で離したときのコマンド。途中をつまんでいるときと、抜けない停留所では null。 */
export function trashCommand(grip: BusGrip): CommandMessage | null {
  return grip.kind === "move" && grip.removable
    ? {
        kind: "RemoveBusStop",
        stopIndex: grip.stop.index,
        stopGeneration: grip.stop.generation,
      }
    : null;
}
