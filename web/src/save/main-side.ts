// 画面の側の保存と読み込み。起動したときに続きから始めるか新しく始めるかを選ばせ、
// Worker から届いた保存データを IndexedDB に書く。手動保存の欄もここで作る。

import { resetUtilityTrends } from "../city-panel.ts";
import { compactMoney } from "../finance.ts";
import {
  describeSave,
  describeSavedAt,
  isSaveFromWorker,
  type SavedView,
  type SaveFromWorker,
  type SaveRecord,
  type SaveToWorker,
  SLOT_NAMES,
  SLOTS,
  type SlotId,
  savedPicture,
  savedView,
  unreadableReason,
} from "./protocol.ts";
import { SaveStore } from "./store.ts";

const MANUAL_SLOTS = SLOTS.filter((s) => s.startsWith("manual-"));
const AUTO_SAVE_LOCK = "chizu-auto-save";

// 自動保存の枠に書けるタブを 1 つに限る。取れたら、ページを閉じるまで持ち続ける
function holdAutoSaveLock(): Promise<boolean> {
  if (!("locks" in navigator)) {
    return Promise.resolve(true);
  }
  return new Promise((resolve) => {
    navigator.locks
      .request(AUTO_SAVE_LOCK, { ifAvailable: true }, (lock) => {
        resolve(lock !== null);
        return lock === null ? undefined : new Promise<never>(() => {});
      })
      .catch(() => resolve(true));
  });
}

function make<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  text = "",
  attrs: Record<string, string> = {},
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  el.textContent = text;
  for (const [k, v] of Object.entries(attrs)) {
    el.setAttribute(k, v);
  }
  return el;
}

const SVG = "http://www.w3.org/2000/svg";
function icon(name: string): SVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "icon save-icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#${name}`);
  svg.append(use);
  return svg;
}

/** 保存データに添える、いまの見え方。 */
export type SaveLook = { view: SavedView; picture: string | null; population: number };

/** うまくいった知らせを出しておく長さ。 */
const NOTICE_MS = 8000;

/** 読み上げるだけの知らせ（うまくいったこと。開いた街を見れば分かる）か、閉じるまで残る知らせ（続く状態、失敗、規則の変化）か。 */
type NoticeKind = "spoken" | "sticky";

export function setupSaves(
  worker: Worker,
  controls: HTMLElement,
  currentLook: () => SaveLook,
  /** 街が変わったとき。view は保存したときに見ていた所で、新しい街と、覚えていない保存データでは null。 */
  onNewCity: (isNew: boolean, view: SavedView | null) => void,
): void {
  const send = (message: SaveToWorker, transfer: Transferable[] = []) =>
    worker.postMessage(message, transfer);
  const storePromise = SaveStore.open();
  const lockPromise = holdAutoSaveLock();
  let records = new Map<SlotId, SaveRecord>();
  let broken = new Set<SlotId>();
  let formatVersion = 0;
  // 保存データを読めないときは false にして、保存を使わずに遊ぶ
  let storage = true;
  let autoSave = true;
  // 読み込みを頼んだ枠。読み込んだあと、作り直した状態ハッシュと比べる
  let loading: SaveRecord | null = null;

  const startDialog = make("dialog", "", { id: "save-start" });
  const startList = make("div", "", { class: "save-cards" });
  const startMessage = make("p", "", { "aria-live": "polite" });
  const progress = make("progress", "", { id: "save-progress", max: "1", value: "0" });
  progress.hidden = true;
  const newButton = make("button", "", { type: "button", id: "save-new", class: "save-card" });
  const newPicture = make("span", "", { class: "save-picture", "data-empty": "" });
  newPicture.append(icon("i-plus"));
  const newName = make("span", "新しく始める", { class: "save-name" });
  newButton.append(newPicture, newName);
  startList.append(newButton);
  const startTitle = make("h2", "街を選ぶ", { id: "save-start-title", class: "dialog-title" });
  startDialog.setAttribute("aria-labelledby", startTitle.id);
  startDialog.append(startTitle, startList, progress, startMessage);
  // Esc で閉じると始め方が決まらないので、閉じさせない
  startDialog.addEventListener("cancel", (event) => event.preventDefault());

  const saveButton = make("button", "保存", { type: "button", id: "save-open" });
  const saveDialog = make("dialog", "", { id: "save-dialog" });
  const saveList = make("div", "", { class: "save-cards" });
  const saveResult = make("p", "", { "aria-live": "polite" });
  const closeButton = make("button", "閉じる", { type: "button", class: "chip" });
  const saveTitle = make("h2", "街を保存する", { id: "save-dialog-title", class: "dialog-title" });
  saveDialog.setAttribute("aria-labelledby", saveTitle.id);
  saveDialog.append(saveTitle, saveList, saveResult, closeButton);
  closeButton.addEventListener("click", () => saveDialog.close());
  // ほかの所を押したら、上書きを取りやめる
  saveDialog.addEventListener(
    "click",
    (event) => {
      for (const card of saveList.querySelectorAll<HTMLElement>("[data-armed]")) {
        if (!card.contains(event.target as Node)) {
          delete card.dataset.armed;
          saveResult.textContent = "";
        }
      }
    },
    { capture: true },
  );
  saveButton.disabled = true;
  saveButton.addEventListener("click", () => {
    renderSaveList();
    saveResult.textContent = "";
    saveDialog.showModal();
  });
  controls.append(saveButton);
  // うまくいったことの知らせ（読み込んだ）は、開いた街を見れば分かるので、地図には重ねず読み上げにだけ出す
  const noticeEl = make("p", "", {
    id: "save-notice",
    class: "icon-label",
    "aria-live": "polite",
    role: "status",
  });
  noticeEl.hidden = true;
  // 続いている状態や、気づかないと困る失敗の知らせは、閉じるまで残す
  const alertsEl = make("div", "", { id: "save-alerts" });
  const noticeHost = document.querySelector("#notices") ?? controls;
  // 地図のラベルは、この下に置かない
  alertsEl.dataset.mapPanel = "";
  noticeHost.append(noticeEl, alertsEl);
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  const showNotice = (text: string, kind: NoticeKind = "spoken") => {
    if (kind === "sticky") {
      for (const item of alertsEl.children) {
        if (item.firstElementChild?.textContent === text) {
          return;
        }
      }
      const item = make("div", "", { class: "save-alert", role: "status" });
      const close = make("button", "×", { type: "button", "aria-label": "閉じる" });
      close.addEventListener("click", () => item.remove());
      item.append(make("span", text), close);
      alertsEl.append(item);
      return;
    }
    noticeEl.textContent = text;
    noticeEl.hidden = false;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => {
      noticeEl.hidden = true;
    }, NOTICE_MS);
  };
  document.body.append(startDialog, saveDialog);

  const BROKEN = "壊れている";

  /** 枠の街の絵。絵を持たない古い保存データは街の印、空きは破線の枠にする。 */
  function cityPicture(slot: SlotId): HTMLElement {
    const box = make("span", "", { class: "save-picture" });
    const record = records.get(slot);
    const src = savedPicture(record?.picture);
    if (src !== null) {
      box.append(make("img", "", { src, alt: "" }));
    } else if (broken.has(slot)) {
      box.append(icon("i-close"));
    } else if (record !== undefined) {
      box.append(icon("i-city"));
    } else {
      box.dataset.empty = "";
    }
    return box;
  }

  /** 日、お金、人口を、上の帯と同じ絵で並べる。 */
  function cityFigures(record: SaveRecord): HTMLElement {
    const row = make("span", "", { class: "save-figures" });
    const figure = (name: string, text: string) => {
      const item = make("span");
      item.append(icon(name), text);
      row.append(item);
    };
    figure("i-clock", `${record.meta.day + 1}日`);
    figure("i-coin", compactMoney(Number(record.meta.money)));
    if (Number.isSafeInteger(record.population)) {
      figure("i-people", (record.population ?? 0).toLocaleString("ja-JP"));
    }
    return row;
  }

  /** 枠 1 つの札。上に街の絵、下に数と、小さく枠の名前と保存した日時を置く。札の全体がボタンである。 */
  function slotCard(
    slot: SlotId,
    id: string,
    verb: string,
    action: string,
    trouble: string | null,
  ): HTMLButtonElement {
    const record = broken.has(slot) ? undefined : records.get(slot);
    const button = make("button", "", { type: "button", class: "save-card", id });
    const picture = cityPicture(slot);
    const mark = make("span", "", { class: "save-action" });
    mark.append(icon(action));
    picture.append(mark);
    button.append(picture);
    let detail = trouble ?? "空き";
    if (record !== undefined && trouble !== BROKEN) {
      detail = [describeSave(record), ...(trouble === null ? [] : [trouble])].join("・");
      button.append(cityFigures(record));
    }
    const at = record === undefined ? "" : ` ${describeSavedAt(record.savedAt, new Date())}`;
    button.append(make("span", `${SLOT_NAMES[slot]}${at}`, { class: "save-name" }));
    if (trouble !== null) {
      button.append(make("span", trouble, { class: "save-trouble" }));
    }
    const label = `${SLOT_NAMES[slot]}${verb}（${detail}）`;
    button.setAttribute("aria-label", label);
    button.title = label;
    return button;
  }

  function startCard(slot: SlotId): HTMLElement {
    const record = records.get(slot);
    let trouble: string | null;
    let button: HTMLButtonElement;
    try {
      trouble = record === undefined ? BROKEN : unreadableReason(record, formatVersion);
      button = slotCard(slot, `load-${slot}`, "の続きから", "i-start", trouble);
    } catch {
      trouble = BROKEN;
      records.delete(slot);
      broken.add(slot);
      button = slotCard(slot, `load-${slot}`, "の続きから", "i-start", trouble);
    }
    button.dataset.load = slot;
    button.disabled = trouble !== null;
    if (trouble !== null) {
      button.dataset.unreadable = "true";
    } else if (record !== undefined) {
      button.addEventListener("click", () => load(record));
    }
    return button;
  }

  function renderStartList(): void {
    // いちばん新しい、読める保存を先頭に大きく置いて、開いたらすぐ選べるようにする
    const savedAt = (slot: SlotId) => records.get(slot)?.savedAt ?? 0;
    const cards = SLOTS.filter((s) => records.has(s) || broken.has(s))
      .sort((a, b) => savedAt(b) - savedAt(a))
      .map(startCard);
    const readable = cards.findIndex((c) => c.dataset.unreadable === undefined);
    const [newest] = readable < 0 ? [] : cards.splice(readable, 1);
    newest?.classList.add("primary");
    newest?.setAttribute("autofocus", "");
    startList.replaceChildren(...(newest === undefined ? [] : [newest]), ...cards, newButton);
  }

  function renderSaveList(): void {
    saveList.replaceChildren(
      ...MANUAL_SLOTS.map((slot) => {
        const button = slotCard(
          slot,
          `store-${slot}`,
          "に保存",
          "i-save",
          broken.has(slot) ? BROKEN : null,
        );
        button.dataset.save = slot;
        const filled = records.has(slot) || broken.has(slot);
        // 中身のある枠は、もう一度押すまで上書きしない
        button.addEventListener("click", () => {
          if (filled && button.dataset.armed === undefined) {
            button.dataset.armed = "";
            saveResult.textContent = "もう一度押すと、前の街に上書きする";
            return;
          }
          delete button.dataset.armed;
          saveResult.textContent = "保存している";
          send({ kind: "save:request", slot });
        });
        return button;
      }),
    );
  }

  const setStartBusy = (busy: boolean) => {
    for (const b of startDialog.querySelectorAll("button")) {
      b.disabled = busy || b.dataset.unreadable === "true";
    }
  };

  function load(record: SaveRecord): void {
    loading = record;
    setStartBusy(true);
    startMessage.textContent = `${SLOT_NAMES[record.slot]}を読み込んでいる`;
    progress.hidden = false;
    progress.value = 0;
    // 枠の記録と街の状態は IndexedDB に残すので、複製を送る
    send({
      kind: "save:start",
      save: {
        meta: record.meta,
        commands: record.commands.slice(0),
        state: record.state?.slice(0) ?? null,
      },
      autoSave: storage && autoSave,
    });
  }

  // 自動保存があれば、新しい街の自動保存で消えないように「自動保存（前の街）」へ退避してから始める
  async function startNew(): Promise<void> {
    loading = null;
    setStartBusy(true);
    const previous = records.get("auto");
    if (storage && autoSave && previous !== undefined) {
      const moved: SaveRecord = { ...previous, slot: "auto-previous" };
      try {
        await (await storePromise).put(moved);
        records.set(moved.slot, moved);
      } catch (error) {
        startMessage.textContent = `前の自動保存を退避できなかったので、始めなかった：${String(error)}`;
        setStartBusy(false);
        return;
      }
    }
    send({ kind: "save:start", save: null, autoSave: storage && autoSave });
  }
  newButton.addEventListener("click", () => void startNew());

  // どこで失敗しても、選ぶ画面と始めるボタンは出す
  async function hello(): Promise<void> {
    try {
      autoSave = await lockPromise;
      if (!autoSave) {
        showNotice("別のタブで遊んでいるので、このタブでは自動保存しない", "sticky");
      }
      try {
        ({ records, broken } = await (await storePromise).list());
      } catch (error) {
        // 読めないまま新しく始めると、自動保存で前の街を上書きしかねない
        storage = false;
        startMessage.textContent = `保存データを読めなかった：${String(error)}`;
        newName.textContent = "保存を使わずに始める（自動保存は切る）";
        startDialog.showModal();
        return;
      }
      if (records.size === 0 && broken.size === 0) {
        await startNew();
        return;
      }
      renderStartList();
    } catch (error) {
      startMessage.textContent = `保存データを並べられなかった：${String(error)}`;
      setStartBusy(false);
    }
    if (!startDialog.open) {
      startDialog.showModal();
    }
  }

  async function store(message: Extract<SaveFromWorker, { kind: "save:data" }>): Promise<void> {
    if (!storage || (message.slot === "auto" && !autoSave)) {
      return;
    }
    const { view, picture, population } = currentLook();
    const record: SaveRecord = {
      slot: message.slot,
      savedAt: Date.now(),
      meta: message.meta,
      commands: message.commands,
      state: message.state,
      view,
      population,
      ...(picture === null ? {} : { picture }),
    };
    try {
      await (await storePromise).put(record);
    } catch (error) {
      const text = `${SLOT_NAMES[message.slot]}に保存できなかった：${String(error)}`;
      showNotice(text, "sticky");
      saveResult.textContent = text;
      return;
    }
    records.set(record.slot, record);
    broken.delete(record.slot);
    // test:wasm が読む
    saveButton.dataset.lastSlot = record.slot;
    saveButton.dataset.lastHash = record.meta.stateHash;
    saveButton.dataset.lastMoney = record.meta.money;
    if (record.slot === "auto") {
      saveButton.dataset.autoSaves = String(Number(saveButton.dataset.autoSaves ?? 0) + 1);
    } else {
      saveResult.textContent = `${SLOT_NAMES[record.slot]}に保存した`;
      renderSaveList();
    }
  }

  worker.addEventListener("message", (event: MessageEvent<unknown>) => {
    const message = event.data;
    if (!isSaveFromWorker(message)) {
      return;
    }
    switch (message.kind) {
      case "save:hello":
        formatVersion = message.formatVersion;
        void hello();
        break;
      case "save:progress":
        progress.max = Math.max(message.target, 1);
        progress.value = message.tick;
        // test:wasm が読む
        progress.dataset.reports = String(Number(progress.dataset.reports ?? 0) + 1);
        startMessage.textContent = `読み込んでいる（${Math.floor((100 * message.tick) / Math.max(message.target, 1))}%）`;
        break;
      case "save:load-error":
        startMessage.textContent = `読み込めなかった：${message.message}`;
        progress.hidden = true;
        setStartBusy(false);
        // 保存が 1 つもなければ、選ぶ画面を開かずに始めている。開いて、やり直せるようにする
        if (!startDialog.open) {
          startDialog.showModal();
        }
        break;
      case "save:started": {
        startDialog.close();
        // 別の街になるので、余りの減り方の控えは捨てる
        resetUtilityTrends();
        onNewCity(
          message.loaded === null,
          message.loaded === null ? null : savedView(loading?.view),
        );
        saveButton.disabled = !storage;
        const loaded = message.loaded;
        if (loaded !== null && loading !== null) {
          // test:wasm が読む
          saveButton.dataset.rulesChanged = String(loaded.rulesChanged);
          saveButton.dataset.fromState = String(loaded.fromState);
          saveButton.dataset.loadedHash = loaded.meta.stateHash;
          saveButton.dataset.loadedMoney = loaded.meta.money;
          if (loaded.rulesChanged) {
            showNotice(
              `${SLOT_NAMES[loading.slot]}を読み込んだが、シミュレーションの規則が変わったので、保存したときと違う街になった`,
              "sticky",
            );
          } else {
            showNotice(`${SLOT_NAMES[loading.slot]}を読み込んだ`);
          }
        }
        break;
      }
      case "save:data":
        void store(message);
        break;
    }
  });
}
