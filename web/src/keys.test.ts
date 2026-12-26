import { describe, expect, test } from "vitest";
import { keyAction, PanKeys } from "./keys.ts";

const press = (
  code: string,
  key = "",
  mods: Partial<Record<"ctrlKey" | "metaKey", boolean>> = {},
) => ({
  code,
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  ...mods,
});

describe("keyAction", () => {
  test("Space で一時停止、数字で速度、＋と−で拡大縮小になる", () => {
    expect(keyAction(press("Space", " "))).toEqual({ kind: "pause" });
    expect(["Digit1", "Digit2", "Numpad3", "Digit4"].map((c) => keyAction(press(c)))).toEqual(
      [1, 6, 48, 288].map((speed) => ({ kind: "speed", speed })),
    );
    expect(keyAction(press("Digit5", "5"))).toBeNull();
    expect(keyAction(press("Semicolon", "+"))).toEqual({ kind: "zoom", direction: 1 });
    expect(keyAction(press("Minus", "-"))).toEqual({ kind: "zoom", direction: -1 });
  });

  test("Ctrl や ⌘ と一緒なら何もしない", () => {
    expect(keyAction(press("Digit1", "1", { ctrlKey: true }))).toBeNull();
    expect(keyAction(press("Minus", "-", { metaKey: true }))).toBeNull();
    expect(new PanKeys().press(press("KeyS", "s", { ctrlKey: true }))).toBe(false);
  });
});

describe("PanKeys", () => {
  test("押しているあいだだけ動き、離すと止まる", () => {
    const keys = new PanKeys();
    expect(keys.step(16)).toBeNull();
    expect(keys.press(press("KeyD"))).toBe(true);
    expect(keys.step(100)).toEqual({ dx: 70, dy: 0 });
    keys.release("KeyD");
    expect(keys.step(100)).toBeNull();
  });

  test("斜めでも速さは同じで、反対の向きは打ち消し合う", () => {
    const keys = new PanKeys();
    keys.press(press("ArrowUp"));
    keys.press(press("ArrowRight"));
    const at = keys.step(100);
    expect(Math.hypot(at?.dx ?? 0, at?.dy ?? 0)).toBeCloseTo(70);
    keys.press(press("KeyA"));
    keys.press(press("KeyS"));
    expect(keys.step(100)).toBeNull();
  });

  test("枠が長く空いても、飛びすぎない", () => {
    const keys = new PanKeys();
    keys.press(press("KeyW"));
    expect(keys.step(10_000)).toEqual({ dx: 0, dy: -70 });
  });
});
