import { describe, expect, test } from "vitest";
import table from "./protocol/unlocks.json" with { type: "json" };
import { canUpgradeAt, POLICIES, unlocksBetween } from "./unlocks.ts";

test("改良は、最初の段が使えるようになる段階から勧められる", () => {
  expect([canUpgradeAt(0), canUpgradeAt(1), canUpgradeAt(2), canUpgradeAt(5)]).toEqual([
    false,
    false,
    true,
    true,
  ]);
});

test("一覧にある政策は、どれも画面に名前がある", () => {
  const listed = table.flatMap((u) => ("policy" in u ? [u.policy] : []));
  expect([...listed].sort()).toEqual(POLICIES.map((p) => p.policy).sort());
});

describe("unlocksBetween", () => {
  test("届いた段階までに使えるようになったものだけを並べる", () => {
    expect(unlocksBetween(0, 1)).toEqual(["政策「公園の手入れ」を収支のパネルで入れられる"]);
    expect(unlocksBetween(1, 2)).toEqual(["発電所と浄水場を段 2 に改良できる"]);
    expect(unlocksBetween(3, 4)).toEqual([]);
    expect(unlocksBetween(0, 5)).toHaveLength(4);
  });
});
