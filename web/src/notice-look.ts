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
export function noticeLook({
  id,
  key,
  details,
  without = [],
}: Pick<Notice, "id" | "key" | "details" | "without">) {
  const look = (level: NoticeLook["level"], icons: string[], tools: string[]): NoticeLook => ({
    level,
    icons,
    tools: tools.filter((t) => !without.includes(t)),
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
    case "cut": {
      // 道路につなげば、切れている施設の分の電気や水道が届く
      const kinds = key.split(",");
      const { icons } = supply(kinds.includes("1"), kinds.includes("2"));
      return look("bad", ["i-road", ...icons], ["road-Small"]);
    }
    default:
      return RAIL[id] ?? look("low", ["i-bell"], []);
  }
}

/**
 * 道路から切れた施設があるときは、つなぐ知らせを先頭に出し、足りない資源の施設を建てる手をほかの知らせから外す。
 * 切れた施設をつなげば足りるのに、新しい施設を建てさせないためである。外して手がなくなる知らせは、
 * 切れたことの結果なので、つなぐ知らせの詳しい文に見出しを移してまとめる。
 */
export function foldCut(notices: readonly Notice[]): Notice[] {
  const cut = notices.find((n) => n.id === "cut");
  if (cut === undefined) {
    return [...notices];
  }
  const kinds = cut.key.split(",");
  const without = [
    ...(kinds.includes("1") ? ["service-PowerPlant", BUY_POWER_FIX] : []),
    ...(kinds.includes("2") ? ["service-WaterPump"] : []),
  ];
  const folded: string[] = [];
  const rest = notices.flatMap((n): Notice[] => {
    if (n.id === "cut") {
      return [];
    }
    if (n.id !== "utility" && n.id !== "stall") {
      return [n];
    }
    if (noticeLook(n).tools.every((t) => without.includes(t))) {
      folded.push(n.headline);
      return [];
    }
    return [{ ...n, without }];
  });
  return [{ ...cut, details: [...cut.details, ...folded] }, ...rest];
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
