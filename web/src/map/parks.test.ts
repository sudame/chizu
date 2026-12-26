import { describe, expect, test } from "vitest";
import { facilityStyle, hex } from "./palette.ts";
import {
  PARK_TREE_COLOR,
  SERVICE_BOTANICAL_GARDEN,
  SERVICE_EXHIBITION_HALL,
  SERVICE_LARGE_PARK,
  SERVICE_OBSERVATION_TOWER,
  SERVICE_SMALL_PARK,
  SERVICE_UNIVERSITY,
} from "./parks.ts";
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

  test("名所も描き足し、長い敷地の名所は横長でも縦長でも同じ数の形で描く", () => {
    for (const [long, kind] of [
      [9, SERVICE_BOTANICAL_GARDEN],
      [9, SERVICE_UNIVERSITY],
      [11, SERVICE_EXHIBITION_HALL],
    ] as const) {
      const wide = meshesOf([0, 0, long, 7, kind]);
      const tall = meshesOf([0, 0, 7, long, kind]);
      expect(wide.facilities.vertexCount).toBe(tall.facilities.vertexCount);
      expect(wide.lotEdges.vertexCount).toBeGreaterThan(0);
    }
    const tower = meshesOf([0, 0, 3, 3, SERVICE_OBSERVATION_TOWER]);
    const plain = meshesOf([0, 0, 3, 3, 1]);
    expect(tower.facilities.vertexCount).toBeGreaterThan(plain.facilities.vertexCount);
  });

  test("木は芝より暗い", () => {
    const sum = (c: readonly number[]) => (c[0] ?? 0) + (c[1] ?? 0) + (c[2] ?? 0);
    expect(sum(PARK_TREE_COLOR)).toBeLessThan(sum(hex("#c8e6c0")));
  });
});
