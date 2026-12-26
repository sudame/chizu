import { describe, expect, test } from "vitest";
import { unlocksBetween } from "./unlocks.ts";

describe("unlocksBetween", () => {
  test("届いた段階までに使えるようになったものだけを並べる", () => {
    expect(unlocksBetween(0, 1)).toEqual([]);
    expect(unlocksBetween(1, 2)).toEqual(["発電所と浄水場を段 2 に改良できる"]);
    expect(unlocksBetween(2, 4)).toEqual([]);
    expect(unlocksBetween(0, 5)).toHaveLength(2);
  });
});
