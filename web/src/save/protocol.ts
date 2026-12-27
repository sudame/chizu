// 保存と読み込みのために、メインスレッドと Worker のあいだでやりとりするメッセージ。
// protocol/messages.ts とは別の kind（"save:" で始まる）にして、それぞれの側で別に受ける。

/** auto-previous は、自動保存があるときに新しく始めたら、前の街の自動保存を退避しておく枠。 */
export const SLOTS = ["auto", "auto-previous", "manual-1", "manual-2", "manual-3"] as const;
export type SlotId = (typeof SLOTS)[number];

/** chizu-wasm の SavePayload の meta。 */
export type SaveMeta = {
  formatVersion: number;
  seed: string;
  tick: number;
  /** 記録の件数。読み込むときに記録と突き合わせる。 */
  commandCount: number;
  day: number;
  secondOfDay: number;
  money: string;
  stateHash: string;
};

/** 地図の見ている所。x と y は真ん中のマスの座標、zoom は 1 マスのピクセル数。 */
export type SavedView = { x: number; y: number; zoom: number };

/** 使える値なら SavedView として返す。古い保存データにはなく、崩れていても街は読めるので、断らずに null にする。 */
export function savedView(value: unknown): SavedView | null {
  if (!isObject(value)) {
    return null;
  }
  const { x, y, zoom } = value;
  return typeof x === "number" &&
    typeof y === "number" &&
    typeof zoom === "number" &&
    Number.isFinite(x) &&
    Number.isFinite(y) &&
    Number.isFinite(zoom) &&
    zoom > 0
    ? { x, y, zoom }
    : null;
}

/**
 * IndexedDB の 1 枠に書くもの。commands は記録を encode したもの。state は街の状態を書き出したもので、
 * 街の状態を入れる前の保存データにはない。読み込むときは state があればそこから開き、なければ記録を再生する。
 */
export type SaveRecord = SaveContent & {
  slot: SlotId;
  /** ファイルから開いた街なら、開いたときの記録。いまの記録と同じなら、開いてから何も操作していない。 */
  openedCommands?: ArrayBuffer;
};

/** 1 つの街の保存データ。枠にも、ダウンロードするファイルにも、これを書く。 */
export type SaveContent = {
  /** 保存した日時（Date.now()）。 */
  savedAt: number;
  meta: SaveMeta;
  commands: ArrayBuffer;
  state?: ArrayBuffer;
  /** 保存したときに見ていた所。開いたときに同じ所を見せる。 */
  view?: SavedView;
  /** 枠に並べる街の絵（データの URL）。 */
  picture?: string;
  population?: number;
};

/** 保存データの行き先。file は、ファイルにしてダウンロードする。 */
export type SaveTarget = SlotId | "file";

/** Worker に渡して読み込む保存データ。 */
export type SaveBody = { meta: SaveMeta; commands: ArrayBuffer; state: ArrayBuffer | null };

export type SaveToWorker =
  /** save が null なら新しく始める。autoSave が false なら自動保存しない。 */
  | {
      kind: "save:start";
      save: SaveBody | null;
      autoSave: boolean;
    }
  | { kind: "save:request"; target: SaveTarget };

export type SaveFromWorker =
  /** Worker が WASM を読み込み、始め方を待っている。 */
  | { kind: "save:hello"; formatVersion: number }
  | { kind: "save:progress"; tick: number; target: number }
  /** 読み込めなかった。Worker は次の save:start を待つ。 */
  | { kind: "save:load-error"; message: string }
  /**
   * 街ができた。読み込んだときは、作り直した街の meta を添える。rulesChanged は、作り直した街の
   * 状態ハッシュが保存したときと違う（シミュレーションの規則が変わった）こと。fromState は、
   * 記録を再生せずに街の状態から開いたこと。
   */
  | {
      kind: "save:started";
      loaded: { meta: SaveMeta; rulesChanged: boolean; fromState: boolean } | null;
    }
  | {
      kind: "save:data";
      target: SaveTarget;
      meta: SaveMeta;
      commands: ArrayBuffer;
      state: ArrayBuffer;
    };

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

export function isSlotId(value: unknown): value is SlotId {
  return SLOTS.some((s) => s === value);
}

function isSaveTarget(value: unknown): value is SaveTarget {
  return value === "file" || isSlotId(value);
}

const count = (v: unknown) => Number.isSafeInteger(v) && (v as number) >= 0;
const matches = (v: unknown, pattern: RegExp) => typeof v === "string" && pattern.test(v);

/** 値まで確かめる。種は 10 進の u64、所持金は整数、状態ハッシュは 16 進の 16 桁の文字列である。 */
export function isSaveMeta(value: unknown): value is SaveMeta {
  return (
    isObject(value) &&
    count(value.formatVersion) &&
    matches(value.seed, /^\d{1,20}$/) &&
    count(value.tick) &&
    count(value.commandCount) &&
    count(value.day) &&
    count(value.secondOfDay) &&
    (value.secondOfDay as number) < 86_400 &&
    matches(value.money, /^-?\d{1,20}$/) &&
    matches(value.stateHash, /^[0-9a-f]{16}$/)
  );
}

export function isSaveRecord(value: unknown): value is SaveRecord {
  return isObject(value) && isSlotId(value.slot) && isSaveContent(value);
}

/**
 * 自動保存を「自動保存（前の街）」へ退避するか。何も操作していない街と、ファイルから開いただけの街は退避しない。
 * 手元のファイルから開き直せるのに、退避してある、ほかに残っていない街を消してしまうためである。
 */
export function worthRetiring(record: SaveRecord): boolean {
  if (record.meta.commandCount === 0) {
    return false;
  }
  const opened = record.openedCommands;
  if (!(opened instanceof ArrayBuffer) || opened.byteLength !== record.commands.byteLength) {
    return true;
  }
  const now = new Uint8Array(record.commands);
  return new Uint8Array(opened).some((b, i) => b !== now[i]);
}

export function isSaveContent(value: unknown): value is SaveContent {
  return (
    isObject(value) &&
    Number.isFinite(value.savedAt) &&
    isSaveMeta(value.meta) &&
    value.commands instanceof ArrayBuffer &&
    (value.state === undefined || value.state instanceof ArrayBuffer)
  );
}

export function isSaveToWorker(value: unknown): value is SaveToWorker {
  if (!isObject(value)) {
    return false;
  }
  switch (value.kind) {
    case "save:start": {
      const s = value.save;
      return (
        typeof value.autoSave === "boolean" &&
        (s === null ||
          (isObject(s) &&
            isSaveMeta(s.meta) &&
            s.commands instanceof ArrayBuffer &&
            (s.state === null || s.state instanceof ArrayBuffer)))
      );
    }
    case "save:request":
      return isSaveTarget(value.target);
    default:
      return false;
  }
}

export function isSaveFromWorker(value: unknown): value is SaveFromWorker {
  if (!isObject(value)) {
    return false;
  }
  switch (value.kind) {
    case "save:hello":
      return Number.isInteger(value.formatVersion);
    case "save:progress":
      return typeof value.tick === "number" && typeof value.target === "number";
    case "save:load-error":
      return typeof value.message === "string";
    case "save:started":
      return (
        value.loaded === null ||
        (isObject(value.loaded) &&
          isSaveMeta(value.loaded.meta) &&
          typeof value.loaded.rulesChanged === "boolean" &&
          typeof value.loaded.fromState === "boolean")
      );
    case "save:data":
      return (
        isSaveTarget(value.target) &&
        isSaveMeta(value.meta) &&
        value.commands instanceof ArrayBuffer &&
        value.state instanceof ArrayBuffer
      );
    default:
      return false;
  }
}

/** 絵として使える値なら返す。よそのアドレスを読みに行かないよう、データの URL だけを受け取る。 */
export function savedPicture(value: unknown): string | null {
  return typeof value === "string" && /^data:image\/(webp|png);base64,/.test(value) ? value : null;
}

const pad = (n: number) => String(n).padStart(2, "0");

const sameDay = (a: Date, b: Date) =>
  a.getFullYear() === b.getFullYear() &&
  a.getMonth() === b.getMonth() &&
  a.getDate() === b.getDate();

/** 枠に並べる、保存した日時。今日なら時刻だけ、今年なら年を省く。 */
export function describeSavedAt(savedAt: number, now: Date): string {
  const at = new Date(savedAt);
  const time = `${pad(at.getHours())}:${pad(at.getMinutes())}`;
  if (sameDay(at, now)) {
    return time;
  }
  const date = `${at.getMonth() + 1}/${at.getDate()} ${time}`;
  return at.getFullYear() === now.getFullYear() ? date : `${at.getFullYear()}/${date}`;
}

/** 読み上げと、乗せたときに出す説明。保存した日時、ゲーム内の日付、所持金、人口。 */
export function describeSave(record: SaveContent): string {
  const at = new Date(record.savedAt);
  const saved = `${at.getFullYear()}/${pad(at.getMonth() + 1)}/${pad(at.getDate())} ${pad(at.getHours())}:${pad(at.getMinutes())}`;
  const { day, secondOfDay, money } = record.meta;
  const clock = `${day + 1} 日目 ${pad(Math.floor(secondOfDay / 3600))}:${pad(Math.floor(secondOfDay / 60) % 60)}`;
  const people = Number.isSafeInteger(record.population)
    ? `・人口 ${record.population?.toLocaleString("ja-JP")}`
    : "";
  return `${saved} 保存・${clock}・お金 ${BigInt(money).toLocaleString("ja-JP")}${people}`;
}

/** 読み込めない理由。読み込めるなら null。 */
export function unreadableReason(record: SaveContent, formatVersion: number): string | null {
  if (record.meta.formatVersion !== formatVersion) {
    return `読めない（記録の形式の版 ${record.meta.formatVersion}、読めるのは ${formatVersion}）`;
  }
  return null;
}

export const SLOT_NAMES: Record<SlotId, string> = {
  auto: "自動保存",
  "auto-previous": "自動保存（前の街）",
  "manual-1": "保存 1",
  "manual-2": "保存 2",
  "manual-3": "保存 3",
};
