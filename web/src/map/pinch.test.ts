import { expect, test } from "vitest";
import { Fingers } from "./pinch.ts";

test("1 本の指では何もせず、2 本を広げると、その割合だけ拡大する", () => {
  const fingers = new Fingers();
  fingers.down(1, { x: 100, y: 100 });
  expect(fingers.move(1, { x: 110, y: 100 })).toBeNull();
  fingers.down(2, { x: 210, y: 100 });
  expect(fingers.move(2, { x: 310, y: 100 })).toEqual({
    center: { x: 210, y: 100 },
    dx: 50,
    dy: 0,
    factor: 2,
  });
});

test("3 本目の指は、つまむ動きに入れない", () => {
  const fingers = new Fingers();
  fingers.down(1, { x: 0, y: 0 });
  fingers.down(2, { x: 100, y: 0 });
  fingers.down(3, { x: 0, y: 300 });
  expect(fingers.move(3, { x: 0, y: 500 })).toEqual({
    center: { x: 50, y: 0 },
    dx: 0,
    dy: 0,
    factor: 1,
  });
});

test("指が重なっても、拡大率は有限のままである", () => {
  const fingers = new Fingers();
  fingers.down(1, { x: 0, y: 0 });
  fingers.down(2, { x: 48, y: 0 });
  expect(fingers.move(2, { x: 0, y: 0 })?.factor).toBe(0.5);
  expect(fingers.move(2, { x: 48, y: 0 })?.factor).toBe(2);
});

test("1 本を離すと、残った指が分かる", () => {
  const fingers = new Fingers();
  fingers.down(1, { x: 0, y: 0 });
  fingers.down(2, { x: 48, y: 0 });
  expect(fingers.only()).toBeNull();
  fingers.up(1);
  expect(fingers.only()).toEqual({ id: 2, at: { x: 48, y: 0 } });
});
