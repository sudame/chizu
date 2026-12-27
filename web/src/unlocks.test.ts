import { describe, expect, test } from "vitest";
import table from "./protocol/unlocks.json" with { type: "json" };
import {
  canUpgradeAt,
  LANDMARKS,
  lockedUntil,
  POLICIES,
  unlockGifts,
  unlocksBetween,
} from "./unlocks.ts";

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

test("名所は、どれも名前と絵があり、段階に届くまでは要る人口を示す", () => {
  const listed = table.flatMap((u) => ("service" in u ? [u.service] : []));
  expect(listed).toEqual(Object.keys(LANDMARKS));
  expect(lockedUntil("BotanicalGarden", 5)).toBe(10_000);
  expect(lockedUntil("BotanicalGarden", 6)).toBeNull();
  expect(lockedUntil("ObservationTower", 6)).toBe(20_000);
  expect(lockedUntil("LargePark", 0)).toBeNull();
  expect(unlockGifts(6, 7)).toEqual([
    { icons: ["i-tower"], note: "", text: "名所「展望タワー」を建てられる" },
  ]);
});

describe("unlocksBetween", () => {
  test("届いた段階までに使えるようになったものだけを並べる", () => {
    expect(unlocksBetween(0, 1)).toEqual(["政策「公園の手入れ」を収支のパネルで入れられる"]);
    expect(unlocksBetween(1, 2)).toEqual(["発電所と浄水場を段 2 に改良できる"]);
    expect(unlocksBetween(3, 4)).toEqual(["政策「電気の買い足し」を収支のパネルで入れられる"]);
    expect(unlocksBetween(4, 4)).toEqual([]);
    expect(unlocksBetween(0, 5)).toHaveLength(6);
  });
});
