import { describe, expect, it } from "vitest";
import { type BusLineInfo, gripPreview } from "./bus.ts";
import { dropCommand, gripStop, insertHandles, pickBusGrip, trashCommand } from "./bus-grip.ts";
import { BUS_ID } from "./lines.ts";

/** x の並びの所に停留所を置いた路線。停留所の添え字は x と同じにする。 */
const line = (index: number, xs: number[], looped = false) =>
  ({
    index: BUS_ID + index,
    generation: 1,
    looped,
    stations: xs.map((x) => ({ x, y: 0 })),
    calls: xs.map((x, i) => {
      const next = xs[i + 1] ?? (looped ? xs[0] : undefined);
      const middle = next === undefined ? null : { x: (x + next) / 2, y: 0 };
      return { index: x, generation: 0, at: { x, y: 0 }, middle };
    }),
  }) as unknown as BusLineInfo;

const at = (x: number) => ({ x, y: 0 });
const point = (x: number) => ({ x: x + 0.5, y: 0.5 });
const stop = (index: number) => ({ index, generation: 0 });

describe("停留所をつまむ", () => {
  it("停まるすべての路線の、となりの停留所とつなぐ", () => {
    const lines = [line(0, [0, 20, 40]), line(1, [20, 80])];
    const grip = pickBusGrip(lines, [], point(21), 2);
    expect(grip).toMatchObject({ kind: "move", at: at(20), removable: false });
    expect(grip?.links.map((l) => l.from.x)).toEqual([0, 40, 80]);
    expect(new Set(grip?.links.map((l) => l.color)).size).toBe(2);
  });

  it("環状の路線では、最初と最後の停留所もとなりになる", () => {
    const grip = gripStop([line(0, [0, 20, 40], true)], stop(0));
    expect(grip?.links.map((l) => l.from.x)).toEqual([40, 20]);
  });

  it("離した所へ動かし、同じ所と、路線がもう停まる所では何もしない", () => {
    const grip = gripStop([line(0, [0, 20, 40])], stop(20));
    if (grip === null) {
      throw new Error("つまめない");
    }
    expect(dropCommand(grip, at(24))).toEqual({
      kind: "MoveBusStop",
      stopIndex: 20,
      stopGeneration: 0,
      atX: 24,
      atY: 0,
    });
    expect(dropCommand(grip, at(20))).toBeNull();
    expect(dropCommand(grip, at(40))).toBeNull();
    expect(trashCommand(grip)).toEqual({
      kind: "RemoveBusStop",
      stopIndex: 20,
      stopGeneration: 0,
    });
  });

  it("停留所が 1 つになる路線があれば、抜けない", () => {
    const grip = gripStop([line(0, [0, 20])], stop(20));
    expect(grip && trashCommand(grip)).toBeNull();
  });
});

describe("路線の途中をつまむ", () => {
  it("開いている路線の途中だけをつまみ、停留所のあいだに足す", () => {
    const [a, b] = [line(0, [0, 20, 40]), line(1, [100, 140])];
    expect(pickBusGrip([a, b], insertHandles([a], 8), point(120), 2)).toBeNull();
    const grip = pickBusGrip([a, b], insertHandles([a], 8), point(30), 2);
    expect(grip?.links.map((l) => l.from.x)).toEqual([20, 40]);
    expect(grip && dropCommand(grip, at(33))).toMatchObject({
      kind: "InsertBusStop",
      lineIndex: BUS_ID,
      lineGeneration: 1,
      afterIndex: 1,
      atX: 33,
    });
    expect(grip && trashCommand(grip)).toBeNull();
  });

  it("短い区間には、つまむ所を出さない", () => {
    expect(insertHandles([line(0, [0, 6, 40])], 8).map((h) => h.after)).toEqual([1]);
  });

  it("停留所が近ければ、途中より先に選ぶ", () => {
    const a = line(0, [0, 4]);
    expect(pickBusGrip([a], insertHandles([a], 0), point(1.4), 3)?.kind).toBe("move");
  });
});

it("つまんでいるあいだは、となりからの線と、離すと決まる停留所を描く", () => {
  const lines = [line(0, [0, 20, 40])];
  const grip = gripStop(lines, stop(20));
  if (grip === null) {
    throw new Error("つまめない");
  }
  const draw = (next: { at: { x: number; y: number }; ok: boolean } | null) =>
    gripPreview({ stops: [], lines }, grip, next).vertexCount;
  expect(draw({ at: at(24), ok: false })).toBeGreaterThan(draw(null));
  expect(draw({ at: at(24), ok: true })).toBeGreaterThan(draw({ at: at(24), ok: false }));
});
