// 画面の側の保存と読み込み。起動したときに続きから始めるか新しく始めるかを選ばせ、
// Worker から届いた保存データを IndexedDB に書く。手動保存の欄もここで作る。

import { resetUtilityTrends } from "../city-panel.ts";
import { compactMoney } from "../finance.ts";
import { shortcutText } from "../keys.ts";
import type { LoadingScreen } from "../loading.ts";
import { CityFileError, cityFileName, decodeCityFile, encodeCityFile } from "./file.ts";
import {
  describeSave,
  describeSavedAt,
  isSaveFromWorker,
  type SaveContent,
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
  worthRetiring,
} from "./protocol.ts";
import { SaveStore } from "./store.ts";

const MANUAL_SLOTS = SLOTS.filter((s) => s.startsWith("manual-"));
const AUTO_SAVE_LOCK = "chizu-auto-save";
/** ページを読み直したら、預けた街を開くという、このタブだけの印。 */
const HANDOVER_KEY = "chizu-open-handover";
const FILE_NAME = "ファイルの街";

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
  loadingScreen: LoadingScreen,
  currentLook: () => SaveLook,
  /** 街が変わったとき。view は保存したときに見ていた所で、新しい街と、覚えていない保存データでは null。 */
  onNewCity: (isNew: boolean, view: SavedView | null) => void,
): { openDialog: () => void } {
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
  // 読み込みを頼んだ街。読み込んだあと、作り直した状態ハッシュと比べる
  let loading: {
    name: string;
    fromFile: boolean;
    content: SaveContent;
    openedCommands: ArrayBuffer | null;
  } | null = null;

  // 遊んでいる街をファイルから開いたなら、開いたときの記録
  let openedCommands: ArrayBuffer | null = null;
  // ファイルの街を開いた直後の自動保存に添える見え方。地図の表が届く前なので、いまの画面からは取れない
  let openedLook: Pick<SaveContent, "view" | "picture" | "population"> | null = null;

  const startDialog = make("dialog", "", { id: "save-start" });
  const startList = make("div", "", { class: "save-cards" });
  const startMessage = make("p", "", { "aria-live": "polite" });
  const newButton = make("button", "", { type: "button", id: "save-new", class: "save-card" });
  const newPicture = make("span", "", { class: "save-picture", "data-empty": "" });
  newPicture.append(icon("i-plus"));
  const newName = make("span", "新しく始める", { class: "save-name" });
  newButton.append(newPicture, newName);
  const startFileButton = fileCard("start-file", "ファイルから開く", "i-file-open");
  startList.append(newButton, startFileButton);
  const startTitle = make("h2", "街を選ぶ", { id: "save-start-title", class: "dialog-title" });
  startDialog.setAttribute("aria-labelledby", startTitle.id);
  startDialog.append(startTitle, startList, startMessage);
  // Esc で閉じると始め方が決まらないので、閉じさせない
  startDialog.addEventListener("cancel", (event) => event.preventDefault());

  // 端末によっては、知らない拡張子のファイルを選べなくするので、種類は絞らない
  const fileInput = make("input", "", { type: "file", id: "save-file-input" });
  fileInput.hidden = true;
  document.body.append(fileInput);
  startFileButton.addEventListener("click", () => fileInput.click());

  const downloadButton = fileCard("save-download", "ファイルに保存", "i-file-save");
  const openFileButton = fileCard("save-open-file", "ファイルから開く", "i-file-open");
  downloadButton.addEventListener("click", () => {
    saveResult.textContent = "ファイルにしている";
    send({ kind: "save:request", target: "file" });
  });
  openFileButton.addEventListener("click", () => {
    // 自動保存を持たないタブでは、いまの街を残せないので、もう一度押すまで開かない
    if (!autoSave && openFileButton.dataset.armed === undefined) {
      openFileButton.dataset.armed = "";
      saveResult.textContent = "もう一度押すと、いまの街を残さずに、ファイルの街を選ぶ";
      return;
    }
    delete openFileButton.dataset.armed;
    fileInput.click();
  });

  const saveButton = make("button", "保存", { type: "button", id: "save-open" });
  saveButton.title = `街を保存する\n${shortcutText("S")}`;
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
  const openDialog = () => {
    // 街が始まるまでは、保存するものがない
    if (saveButton.disabled) {
      return;
    }
    renderSaveList();
    saveResult.textContent = "";
    saveDialog.showModal();
  };
  saveButton.addEventListener("click", openDialog);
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

  /** ファイルに書く札と、ファイルから開く札。枠の札と並べ、絵の所に大きな印を置く。 */
  function fileCard(id: string, name: string, mark: string): HTMLButtonElement {
    const button = make("button", "", { type: "button", class: "save-card save-file", id });
    const picture = make("span", "", { class: "save-picture" });
    picture.append(icon(mark));
    button.append(picture, make("span", name, { class: "save-name" }));
    return button;
  }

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
      button.addEventListener("click", () =>
        load(record, SLOT_NAMES[record.slot], false, record.openedCommands ?? null),
      );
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
    startList.replaceChildren(
      ...(newest === undefined ? [] : [newest]),
      ...cards,
      newButton,
      startFileButton,
    );
  }

  function renderSaveList(): void {
    openFileButton.disabled = !storage;
    delete openFileButton.dataset.armed;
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
          send({ kind: "save:request", target: slot });
        });
        // 保存データを読み書きできないときも、ファイルには残せる
        button.disabled = !storage;
        return button;
      }),
      downloadButton,
      openFileButton,
    );
  }

  const setStartBusy = (busy: boolean) => {
    for (const b of startDialog.querySelectorAll("button")) {
      b.disabled = busy || b.dataset.unreadable === "true";
    }
  };

  function load(
    content: SaveContent,
    name: string,
    fromFile: boolean,
    openedCommands: ArrayBuffer | null,
  ): void {
    loading = { name, fromFile, content, openedCommands };
    setStartBusy(true);
    startMessage.textContent = "";
    // 進み具合は読み込み画面のバーで見せる。選ぶのを待っていたなら、バーは始めから伸ばす
    if (startDialog.open) {
      loadingScreen.advance((p) => p.restart());
      // 隠れているうちに縮めきる。同じ枠で見せると、バーが逆に縮む動きが見える
      void startDialog.offsetWidth;
      startDialog.close();
    }
    // 枠の記録と街の状態は IndexedDB に残すので、複製を送る
    send({
      kind: "save:start",
      save: {
        meta: content.meta,
        commands: content.commands.slice(0),
        state: content.state?.slice(0) ?? null,
      },
      autoSave: storage && autoSave,
    });
  }

  /** 次の自動保存で消えないように、前の街の自動保存を「自動保存（前の街）」へ退避する。 */
  async function retireAutoSave(): Promise<void> {
    const previous = records.get("auto");
    if (storage && autoSave && previous !== undefined && worthRetiring(previous)) {
      const moved: SaveRecord = { ...previous, slot: "auto-previous" };
      await (await storePromise).put(moved);
      records.set(moved.slot, moved);
    }
  }

  async function startNew(): Promise<void> {
    loading = null;
    setStartBusy(true);
    try {
      await retireAutoSave();
    } catch (error) {
      startMessage.textContent = `前の自動保存を退避できなかったので、始めなかった：${String(error)}`;
      setStartBusy(false);
      return;
    }
    send({ kind: "save:start", save: null, autoSave: storage && autoSave });
  }

  // 開いた街がすぐに自動保存へ残るようにする。前の街の自動保存は、開けたと分かってから退避する
  async function keepOpenedFile(): Promise<void> {
    if (!storage || !autoSave) {
      return;
    }
    try {
      await retireAutoSave();
    } catch (error) {
      autoSave = false;
      showNotice(
        `前の自動保存を退避できなかったので、このタブでは自動保存しない：${String(error)}`,
        "sticky",
      );
      return;
    }
    send({ kind: "save:request", target: "auto" });
  }

  // 遊んでいる途中では、Worker は街を差し替えられない。いまの街を自動保存に残し、ファイルの街を預けてから、
  // ページを読み直して開く
  let onAutoSaved: ((saved: boolean) => void) | null = null;
  async function reopenWith(content: SaveContent): Promise<void> {
    if (autoSave) {
      const saved = new Promise<boolean>((resolve) => {
        onAutoSaved = resolve;
      });
      send({ kind: "save:request", target: "auto" });
      if (!(await saved)) {
        throw new CityFileError("いまの街を自動保存に残せなかった");
      }
    }
    await (await storePromise).putHandover(content);
    sessionStorage.setItem(HANDOVER_KEY, "1");
    location.reload();
  }

  async function openFile(file: File): Promise<void> {
    const inGame = !startDialog.open;
    const message = inGame ? saveResult : startMessage;
    const setBusy = (busy: boolean) => {
      if (inGame) {
        openFileButton.disabled = busy;
      } else {
        setStartBusy(busy);
      }
    };
    message.textContent = `${FILE_NAME}を読み込んでいる`;
    setBusy(true);
    try {
      const content = await decodeCityFile(file);
      const trouble = unreadableReason(content, formatVersion);
      if (trouble !== null) {
        throw new CityFileError(trouble);
      }
      if (inGame) {
        await reopenWith(content);
      } else {
        load(content, FILE_NAME, true, content.commands);
      }
    } catch (error) {
      const reason = error instanceof CityFileError ? error.message : String(error);
      message.textContent = `ファイルを開けなかった：${reason}`;
      setBusy(false);
    }
  }
  fileInput.addEventListener("change", () => {
    const file = fileInput.files?.[0];
    if (file !== undefined) {
      void openFile(file);
    }
    // 同じファイルを選び直しても、change が届くようにする
    fileInput.value = "";
  });

  /** 読み直す前に預けた街。預けていなければ null。 */
  async function takeHandover(): Promise<SaveContent | null> {
    if (sessionStorage.getItem(HANDOVER_KEY) === null) {
      return null;
    }
    sessionStorage.removeItem(HANDOVER_KEY);
    return (await storePromise).takeHandover();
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
      const handover = await takeHandover();
      if (handover !== null) {
        // 開けなかったときに、選ぶ画面を出せるようにしておく
        renderStartList();
        load(handover, FILE_NAME, true, handover.commands);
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

  async function download(content: SaveContent): Promise<void> {
    try {
      const url = URL.createObjectURL(await encodeCityFile(content));
      const link = make("a", "", { href: url, download: cityFileName(content) });
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
      saveResult.textContent = "ファイルに保存した";
    } catch (error) {
      saveResult.textContent = `ファイルに保存できなかった：${String(error)}`;
    }
  }

  /** 保存データを行き先に書く。書けたかを返す。 */
  async function store(message: Extract<SaveFromWorker, { kind: "save:data" }>): Promise<boolean> {
    const { target } = message;
    if (target !== "file" && (!storage || (target === "auto" && !autoSave))) {
      return false;
    }
    const look = currentLook();
    let shown: Pick<SaveContent, "view" | "picture" | "population"> = {
      view: look.view,
      population: look.population,
      ...(look.picture === null ? {} : { picture: look.picture }),
    };
    if (target === "auto" && openedLook !== null) {
      shown = openedLook;
      openedLook = null;
    }
    const content: SaveContent = {
      savedAt: Date.now(),
      meta: message.meta,
      commands: message.commands,
      state: message.state,
      ...shown,
    };
    if (target === "file") {
      await download(content);
      return true;
    }
    const record: SaveRecord = {
      ...content,
      slot: target,
      ...(openedCommands === null ? {} : { openedCommands }),
    };
    try {
      await (await storePromise).put(record);
    } catch (error) {
      const text = `${SLOT_NAMES[target]}に保存できなかった：${String(error)}`;
      showNotice(text, "sticky");
      saveResult.textContent = text;
      return false;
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
    return true;
  }

  worker.addEventListener("message", (event: MessageEvent<unknown>) => {
    const message = event.data;
    if (!isSaveFromWorker(message)) {
      return;
    }
    switch (message.kind) {
      case "save:hello":
        formatVersion = message.formatVersion;
        loadingScreen.advance((p) => p.started());
        void hello();
        break;
      case "save:progress":
        loadingScreen.advance((p) => p.restore(message.tick / Math.max(message.target, 1)));
        // 街の状態から開けたときは、はじめから終わりまで進んでいる。開けないのは、ふつう版が変わったからである
        if (message.tick < message.target) {
          loadingScreen.explain("adjust");
        }
        // test:wasm が読む
        saveButton.dataset.restoreReports = String(
          Number(saveButton.dataset.restoreReports ?? 0) + 1,
        );
        break;
      case "save:load-error":
        loadingScreen.explain(null);
        startMessage.textContent = `読み込めなかった：${message.message}`;
        setStartBusy(false);
        // 保存が 1 つもなければ、選ぶ画面を開かずに始めている。開いて、やり直せるようにする
        if (!startDialog.open) {
          startDialog.showModal();
        }
        break;
      case "save:started": {
        startDialog.close();
        loadingScreen.advance((p) => p.city());
        loadingScreen.explain(null);
        // 別の街になるので、余りの減り方の控えは捨てる
        resetUtilityTrends();
        onNewCity(
          message.loaded === null,
          message.loaded === null ? null : savedView(loading?.content.view),
        );
        saveButton.disabled = false;
        openedCommands = loading?.openedCommands ?? null;
        if (loading?.fromFile) {
          const { view, picture, population } = loading.content;
          openedLook = {
            ...(view === undefined ? {} : { view }),
            ...(picture === undefined ? {} : { picture }),
            ...(population === undefined ? {} : { population }),
          };
          void keepOpenedFile();
        }
        const loaded = message.loaded;
        if (loaded !== null && loading !== null) {
          // test:wasm が読む
          saveButton.dataset.rulesChanged = String(loaded.rulesChanged);
          saveButton.dataset.fromState = String(loaded.fromState);
          saveButton.dataset.loadedHash = loaded.meta.stateHash;
          saveButton.dataset.loadedMoney = loaded.meta.money;
          if (loaded.rulesChanged) {
            showNotice(
              `${loading.name}を読み込んだが、シミュレーションの規則が変わったので、保存したときと違う街になった`,
              "sticky",
            );
          } else {
            showNotice(`${loading.name}を読み込んだ`);
          }
        }
        break;
      }
      case "save:data":
        void store(message).then((saved) => {
          if (message.target === "auto") {
            onAutoSaved?.(saved);
            onAutoSaved = null;
          }
        });
        break;
    }
  });
  return { openDialog };
}
