// 知らせの絵。何が困っているかの絵と、直す道具を決める。一覧は、文を読まなくても、困りごとと次の手が分かるようにする。

import { BUY_POWER_REASON } from "./city-panel.ts";
import type { Notice, Target } from "./notice-center.ts";

export type NoticeLook = {
  /** bad は止まっている、届かない。low はこのままだと困る。 */
  level: "bad" | "low";
  /** 困っていることの絵（index.html の symbol の id）。 */
  icons: string[];
  /** 直すのに使う道具（data-tool の名前）。押すとその道具を持つ。 */
  tools: string[];
};

const ZONES = [
  { icon: "i-home", tool: "zone-ResidentialLow" },
  { icon: "i-shop", tool: "zone-Commercial" },
  { icon: "i-factory", tool: "zone-Industrial" },
  { icon: "i-office", tool: "zone-Office" },
];

/** 道具の代わりに、収支の欄の政策へ移るボタンの名前。 */
export const BUY_POWER_FIX = "policy-BuyPower";

function supply(power: boolean, water: boolean): Pick<NoticeLook, "icons" | "tools"> {
  return {
    icons: [...(power ? ["i-bolt"] : []), ...(water ? ["i-drop"] : [])],
    tools: [...(power ? ["service-PowerPlant"] : []), ...(water ? ["service-WaterPump"] : [])],
  };
}

const RAIL: Readonly<Record<string, NoticeLook>> = {
  "rail-stopped": { level: "bad", icons: ["i-rail"], tools: ["rail"] },
  "rail-halted": { level: "bad", icons: ["i-rail"], tools: ["rail"] },
  "rail-crowded": { level: "low", icons: ["i-rail", "i-people"], tools: [] },
  "rail-gave-up": { level: "low", icons: ["i-rail", "i-clock"], tools: [] },
  "rail-unused": { level: "low", icons: ["i-rail"], tools: [] },
  "rail-overlap": { level: "low", icons: ["i-overlap"], tools: [] },
};

/** 知らせの種類と状態から、見た目を決める。key の形は、知らせを作る側（growth-notice.ts など）が決める。 */
export function noticeLook({ id, key, details }: Pick<Notice, "id" | "key" | "details">) {
  const look = (level: NoticeLook["level"], icons: string[], tools: string[]): NoticeLook => ({
    level,
    icons,
    tools,
  });
  switch (id) {
    case "utility": {
      const text = details.join("");
      const { icons, tools } = supply(text.includes("発電所"), text.includes("浄水場"));
      if (details.includes(BUY_POWER_REASON)) {
        tools.push(BUY_POWER_FIX);
      }
      return look(key.startsWith("short") ? "bad" : "low", icons, tools);
    }
    case "stall": {
      const [power, water] = key.split(":");
      const { icons, tools } = supply(power === "true", water === "true");
      return look("bad", icons, tools);
    }
    case "lot": {
      const zones = key.split(",").flatMap((z) => ZONES[Number(z)] ?? []);
      return look(
        "low",
        zones.map((z) => z.icon),
        zones.map((z) => z.tool),
      );
    }
    case "parking":
      return look("low", ["i-parking"], []);
    case "carless": {
      // 駐車場はあるのに道路に面していなければ、先に道路を引く
      const noRoad = details.join("").includes("駐車場の前に道路を引く");
      return look("low", ["i-car"], [...(noRoad ? ["road-Small"] : []), "service-ParkingLot"]);
    }
    case "debt":
      return look("bad", ["i-coin"], []);
    case "fire":
      return look("low", ["i-fire"], ["service-FireHouse"]);
    case "cut":
      return look("bad", ["i-road"], ["road-Small"]);
    default:
      return RAIL[id] ?? look("low", ["i-bell"], []);
  }
}

/** 直す道具で移る先。前に移った先がその道具で直せるなら留まり、なければ直せる最初の所にする。 */
export function fixTarget(
  tool: string,
  targets: readonly (Target & { lacks?: number })[],
  last: Target | null,
): Target | null {
  // 止まっている区画は、足りないものが道路網ごとに違う（電気が 1、水道が 2 の和）
  const bit = tool === "service-PowerPlant" ? 1 : tool === "service-WaterPump" ? 2 : 0;
  const fits = targets.filter(({ lacks }) => lacks === undefined || bit === 0 || lacks & bit);
  return fits.find((t) => t.x === last?.x && t.y === last.y) ?? fits[0] ?? null;
}
