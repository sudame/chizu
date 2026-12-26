import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { LabelLayer } from "./label-layer.ts";

/** 描く命令を受け流すだけの canvas。置いたラベルの文字は dataset.labels に出る。 */
function fakeCanvas(): HTMLCanvasElement {
  const ctx = new Proxy({} as Record<string | symbol, unknown>, {
    get: (own, name) =>
      own[name] ??
      (name === "measureText" ? (text: string) => ({ width: text.length * 8 }) : () => undefined),
  });
  return {
    width: 0,
    height: 0,
    dataset: {},
    getContext: () => ctx,
  } as unknown as HTMLCanvasElement;
}

describe("画像のための写し", () => {
  beforeEach(() => {
    const observer = class {
      observe() {}
    };
    vi.stubGlobal("ResizeObserver", observer);
    vi.stubGlobal("MutationObserver", observer);
    vi.stubGlobal("document", {
      body: {},
      createElement: fakeCanvas,
      querySelectorAll: () => [],
    });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  test("建物の中の台数は、画面と同じく駐車場の主題図のあいだだけ入れる", () => {
    const layer = new LabelLayer(fakeCanvas());
    layer.setBuildings([10, 20, 11, 21, 1, 1, 3], [], new Map());
    layer.setIndoorParked(new Map([["10,20", 12]]));
    const labels = () =>
      layer.image({ x: 11, y: 21, zoom: 16 }, { width: 400, height: 300 }, 1).dataset.labels;
    expect(labels()).toBeFalsy();
    layer.showParking(true);
    expect(labels()).toBe("P 12");
  });
});
