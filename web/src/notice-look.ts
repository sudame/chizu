// 知らせの絵。何が困っているかの絵と、直す道具を決める。一覧は、文を読まなくても、困りごとと次の手が分かるようにする。

import type { Notice } from "./notice-center.ts";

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
    case "carless":
      return look("low", ["i-car"], ["service-ParkingLot"]);
    case "cut":
      return look("bad", ["i-road"], ["road-Small"]);
    default:
      return RAIL[id] ?? look("low", ["i-bell"], []);
  }
}
