import { expect, test } from "vitest";
import { toolHint } from "./tools.ts";

test("「見る」のほかは、道具を選んだだけで使い方が出る", () => {
  expect(toolHint({ kind: "none" })).toBe("");
  expect(toolHint({ kind: "zone", zone: "Commercial" })).toContain("引きずって塗る");
  expect(toolHint({ kind: "bulldoze" })).toContain("囲む");
  expect(toolHint({ kind: "road", road: "Small" })).toContain("始点");
  expect(toolHint({ kind: "road", road: "Small" }, true)).toContain("なぞって");
});
