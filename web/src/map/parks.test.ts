import { describe, expect, test } from "vitest";
import { facilityStyle, hex } from "./palette.ts";
import { PARK_TREE_COLOR, SERVICE_LARGE_PARK, SERVICE_SMALL_PARK } from "./parks.ts";
import { buildingMeshes } from "./roads.ts";

const meshesOf = (facility: number[]) =>
  buildingMeshes(new Float64Array(), new Float64Array(facility));

describe("公園の描き足し", () => {
  test("敷地は芝の緑で塗り、木は寄りの段の層にだけ入る", () => {
    for (const [kind, side] of [
      [SERVICE_SMALL_PARK, 2],
      [SERVICE_LARGE_PARK, 6],
    ] as const) {
      expect(facilityStyle(kind).site).toBe("#c8e6c0");
      const park = meshesOf([10, 20, 9 + side, 19 + side, kind]);
      const plant = meshesOf([10, 20, 9 + side, 19 + side, 1]);
      expect(park.facilities.vertexCount).toBeGreaterThan(plant.facilities.vertexCount);
      expect(park.lotEdges.vertexCount).toBeGreaterThan(0);
      expect(plant.lotEdges.vertexCount).toBe(0);
    }
  });

  test("木は芝より暗い", () => {
    const sum = (c: readonly number[]) => (c[0] ?? 0) + (c[1] ?? 0) + (c[2] ?? 0);
    expect(sum(PARK_TREE_COLOR)).toBeLessThan(sum(hex("#c8e6c0")));
  });
});
