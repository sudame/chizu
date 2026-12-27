import { readFileSync } from "node:fs";
import { gunzipSync, gzipSync } from "node:zlib";
import type { FileChooser, Page } from "@playwright/test";
import { drawSlowly, openHudDetails, pickSpeed, pickTool } from "../scripts/ui.ts";
import { UNTIL_HOMES, WITHOUT_UTILITIES } from "./cities.ts";
import { buildCity, TICKS_PER_DAY } from "./city.ts";
import { expect, type Game, test } from "./fixtures.ts";

// 保存の知らせが消えるまでの時間（main-side.ts の NOTICE_MS）に少し足した長さ
const NOTICE_FADE_MS = 9_000;

const startDialog = (page: Page) => page.locator("#save-start");
const slot = (page: Page, name: string) => startDialog(page).locator(`[data-load="${name}"]`);

/** 家の建った街を開き、画面から保存 1 に保存して、保存したハッシュと所持金を返す。止めたまま戻る。 */
async function saveToSlot1(page: Page, game: Game): Promise<{ hash: string; money: string }> {
  await game.open(WITHOUT_UTILITIES, 4, UNTIL_HOMES);
  // 画面から打ったコマンドも保存データに入ることを見るため、道路を引き、時間を進めてから保存する
  await pickTool(page, "road-Small");
  await game.clickTile(34, 20);
  const { outcome } = await game.outcomeOf(() => game.clickTile(34, 32));
  expect(outcome).toBe("Applied");
  await page.keyboard.press("Escape");
  const loaded = await game.tick();
  await game.resume();
  await pickSpeed(page, 48);
  await expect.poll(() => game.tick()).toBeGreaterThan(loaded + 100);
  await game.pause();
  await expect(page.locator("#city-numbers")).toHaveAttribute("data-buildings", /^[1-9]/);
  await openHudDetails(page);
  await game.saveOpen.click();
  // 保存 1 には開いた街が入っているので、もう一度押すまで上書きしない
  const card = page.locator('#save-dialog button[data-save="manual-1"]');
  await card.click();
  await expect(card).toHaveAttribute("data-armed", "");
  await expect(game.saveOpen).not.toHaveAttribute("data-last-slot", "manual-1");
  await card.click();
  await expect(game.saveOpen).toHaveAttribute("data-last-slot", "manual-1");
  const hash = (await game.saveOpen.getAttribute("data-last-hash")) ?? "";
  const money = (await game.saveOpen.getAttribute("data-last-money")) ?? "";
  expect(hash).toMatch(/^[0-9a-f]{16}$/);
  return { hash, money };
}

/** 保存 1 を書き換える。街の状態を除くか、状態ハッシュを別の値にする。 */
function editSlot1(page: Page, change: { dropState?: true; stateHash?: string }): Promise<void> {
  return page.evaluate(
    (change) =>
      new Promise<void>((resolve, reject) => {
        const open = indexedDB.open("chizu");
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const tx = open.result.transaction("saves", "readwrite");
          // put が成功しても、確定する前にページを読み直すと、書き換えは取り消される
          tx.oncomplete = () => resolve();
          tx.onabort = () => reject(tx.error);
          const store = tx.objectStore("saves");
          const get = store.get("manual-1");
          get.onsuccess = () => {
            const save = get.result;
            if (save.state === undefined) {
              reject(new Error("画面から保存したデータに、街の状態がない"));
              return;
            }
            if (change.dropState) {
              delete save.state;
            }
            save.meta.stateHash = change.stateHash ?? save.meta.stateHash;
            store.put(save);
          };
        };
      }),
    change,
  );
}

test("保存データがないときは、選ぶ画面を出さずに始める", async ({ page, game }) => {
  await game.start();
  await expect(startDialog(page)).not.toHaveAttribute("open");
});

test("ゲーム内の日が変わると自動保存され、続きから始められる", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 4, TICKS_PER_DAY - 100);
  await expect(game.saveOpen).not.toHaveAttribute("data-auto-saves", /^[1-9]/);
  await game.resume();
  await pickSpeed(page, 48);
  await expect(game.saveOpen).toHaveAttribute("data-auto-saves", /^[1-9]/);
  await expect(game.saveOpen).toHaveAttribute("data-last-slot", "auto");
  await expect.poll(() => game.tick()).toBeGreaterThanOrEqual(TICKS_PER_DAY);
  await page.reload();
  await expect(slot(page, "auto")).toBeEnabled();
  await expect(slot(page, "manual-1")).toBeEnabled();
  // 札には、街の絵と、日やお金の数が並ぶ
  await expect(slot(page, "auto").locator(".save-picture img")).toHaveJSProperty(
    "naturalWidth",
    320,
  );
  await expect(slot(page, "auto")).toContainText("2日");
  await expect(slot(page, "auto")).toHaveAttribute("aria-label", /自動保存の続きから.*日目.*人口/);
});

test("保存した街を読み込むと、記録を再生せずに同じ街の続きから始まる", async ({ page, game }) => {
  const saved = await saveToSlot1(page, game);
  expect(saved.money).toBe(await page.locator("#hud").getAttribute("data-money"));
  const tick = await game.tick();
  await game.openSlot("manual-1");
  await expect(game.saveOpen).toHaveAttribute("data-loaded-hash", saved.hash);
  await expect(game.saveOpen).toHaveAttribute("data-loaded-money", saved.money);
  await expect(game.saveOpen).toHaveAttribute("data-from-state", "true");
  await expect(game.saveOpen).toHaveAttribute("data-rules-changed", "false");
  await expect(page.locator("#save-notice")).toContainText("読み込んだ");
  await expect(page.locator("#hud")).toHaveAttribute("data-tick", /./);
  expect(await game.tick()).toBeGreaterThanOrEqual(tick);
  // うまくいった知らせは、数秒で消える
  await expect(page.locator("#save-notice")).toBeHidden();
});

test("街の状態のない保存データは、記録を再生して同じ街になる", async ({ page, game }) => {
  const saved = await saveToSlot1(page, game);
  await editSlot1(page, { dropState: true });
  await game.openSlot("manual-1");
  await expect(game.saveOpen).toHaveAttribute("data-loaded-hash", saved.hash);
  await expect(game.saveOpen).toHaveAttribute("data-from-state", "false");
  await expect(game.saveOpen).toHaveAttribute("data-rules-changed", "false");
});

test("再生した街のハッシュが違っても読み込み、規則が変わったと示す", async ({ page, game }) => {
  const saved = await saveToSlot1(page, game);
  await editSlot1(page, { dropState: true, stateHash: "0000000000000000" });
  await game.openSlot("manual-1");
  await expect(game.saveOpen).toHaveAttribute("data-rules-changed", "true");
  await expect(game.saveOpen).toHaveAttribute("data-from-state", "false");
  await expect(game.saveOpen).toHaveAttribute("data-loaded-hash", saved.hash);
  await expect(page.locator("#save-alerts")).toContainText("規則が変わった");
});

test("形式の版が違う保存データは、読めないと示す", async ({ page, game }) => {
  const save = buildCity([], 1);
  await game.start();
  await game.putSave("manual-1", save);
  await game.putSave("manual-2", { ...save, meta: { ...save.meta, formatVersion: 999 } });
  await page.reload();
  await expect(startDialog(page)).toContainText("読めない");
  await expect(slot(page, "manual-2")).toBeDisabled();
  await expect(slot(page, "manual-1")).toBeEnabled();
  // いちばん新しい、読める保存から選べる
  await expect(slot(page, "manual-1")).toBeFocused();
  await expect(slot(page, "manual-1")).toHaveClass(/primary/);
});

for (const key of ["Control+s", "Meta+s"]) {
  test(`${key} で保存の画面が開き、ブラウザの保存は出ない`, async ({ page, game }) => {
    await game.start();
    await page.evaluate(() => {
      window.addEventListener("keydown", (event) => {
        if (event.key === "s") {
          document.body.dataset.prevented = String(event.defaultPrevented);
        }
      });
    });
    await page.keyboard.press(key);
    await expect(page.locator("#save-dialog")).toBeVisible();
    await expect(page.locator("body")).toHaveAttribute("data-prevented", "true");
    // 開いているあいだにもう一度押しても、ブラウザに渡さない
    await page.evaluate(() => delete document.body.dataset.prevented);
    await page.keyboard.press(key);
    await expect(page.locator("body")).toHaveAttribute("data-prevented", "true");
    await page.keyboard.press("Escape");
    await expect(page.locator("#save-dialog")).toBeHidden();
  });
}

test("値の壊れた保存データは壊れていると示し、ほかの枠は読み込める", async ({ page, game }) => {
  const save = buildCity([], 1);
  await game.start();
  await game.putSave("manual-1", save);
  await game.putSave("manual-3", { ...save, meta: { ...save.meta, money: "abc" } });
  await page.reload();
  await expect(startDialog(page)).toContainText("壊れている");
  await expect(slot(page, "manual-3")).toBeDisabled();
  await slot(page, "manual-1").click();
  await expect(game.saveOpen).toHaveAttribute("data-loaded-hash", save.meta.stateHash);
});

test("新しく始めると、前の自動保存を「自動保存（前の街）」に残す", async ({ page, game }) => {
  await game.start();
  await game.putSave("auto", buildCity(WITHOUT_UTILITIES, UNTIL_HOMES));
  await page.reload();
  await expect(slot(page, "auto")).toBeEnabled();
  await page.locator("#save-new").click();
  await expect(page.locator("#status")).toHaveAttribute("data-state", "running");
  await page.reload();
  await expect(slot(page, "auto-previous")).toBeEnabled();
  await expect(startDialog(page)).toContainText("自動保存（前の街）");
});

test("2 つ目のタブでは、自動保存しないと示し、閉じるまで残す", async ({ page, game, context }) => {
  await game.start();
  const second = await context.newPage();
  await drawSlowly(second);
  await second.goto(page.url());
  const alert = second.locator("#save-alerts .save-alert", { hasText: "別のタブ" });
  await expect(alert).toBeVisible();
  // 数秒で消える知らせなら消えているはずの長さを待つ
  await second.waitForTimeout(NOTICE_FADE_MS);
  await expect(alert).toBeVisible();
  await alert.locator("button").click();
  await expect(alert).toBeHidden();
});

test("保存したときに見ていた所で開く", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 9, UNTIL_HOMES);
  await game.panTo(60, 10);
  const before = await game.camera();
  await openHudDetails(page);
  await game.saveOpen.click();
  await page.locator('#save-dialog button[data-save="manual-2"]').click();
  await expect(game.saveOpen).toHaveAttribute("data-last-slot", "manual-2");
  await game.openSlot("manual-2");
  await expect(game.saveOpen).toHaveAttribute("data-loaded-hash", /./);
  await expect.poll(() => game.camera()).toEqual(before);
});

test("見ていた所を覚えていない保存データは、街全体が収まる所で開く", async ({ page, game }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await game.start();
  // 端から端までが、始まりの倍率（4）では画面の幅に入らない道路
  const road = { type: "BuildRoad", from: [2, 30], to: [120, 30], kind: "Small" };
  await game.putSave("manual-1", buildCity([road], 1), null);
  await game.openSlot("manual-1");
  await expect.poll(async () => (await game.camera()).zoom).toBeLessThan(4);
  expect((await game.screenOf(2, 30)).x).toBeGreaterThan(0);
  expect((await game.screenOf(121, 30)).x).toBeLessThan(390);
});

/** 保存の画面から街をファイルに保存し、そのファイルの場所を返す。 */
async function downloadCity(page: Page, game: Game): Promise<string> {
  await openHudDetails(page);
  await game.saveOpen.click();
  const downloading = page.waitForEvent("download");
  await page.locator("#save-download").click();
  const download = await downloading;
  expect(download.suggestedFilename()).toMatch(/^chizu-day\d+-\d{8}-\d{6}\.chizu$/);
  return download.path();
}

/** 札を押して出るファイルの窓で、ファイルを選ぶ。 */
async function chooseFile(
  page: Page,
  button: "#start-file" | "#save-open-file",
  file: Parameters<FileChooser["setFiles"]>[0],
): Promise<void> {
  const choosing = page.waitForEvent("filechooser");
  await page.locator(button).click();
  await (await choosing).setFiles(file);
}

test("ファイルに保存した街を、保存のないブラウザで開くと、同じ街になる", async ({
  page,
  game,
  browser,
}) => {
  const save = buildCity(WITHOUT_UTILITIES, UNTIL_HOMES);
  await game.load(save);
  await game.pause();
  const money = (await page.locator("#hud").getAttribute("data-money")) ?? "";
  const tick = await game.tick();
  const file = await downloadCity(page, game);

  const elsewhere = await browser.newContext();
  const other = await elsewhere.newPage();
  await drawSlowly(other);
  await other.goto(page.url());
  await expect(other.locator("#hud")).toHaveAttribute("data-tick", /./);
  await openHudDetails(other);
  const saveOpen = other.locator("#save-open");
  await saveOpen.click();
  await chooseFile(other, "#save-open-file", file);
  await expect(saveOpen).toHaveAttribute("data-loaded-money", money);
  await expect(saveOpen).toHaveAttribute("data-from-state", "true");
  await expect(saveOpen).toHaveAttribute("data-rules-changed", "false");
  await expect
    .poll(async () => Number(await other.locator("#hud").getAttribute("data-tick")))
    .toBeGreaterThanOrEqual(tick);
  // 開いた街はすぐ自動保存に入るので、読み直しても続きから始められる
  await expect(saveOpen).toHaveAttribute("data-last-slot", "auto");
  await other.reload();
  await expect(slot(other, "auto")).toBeEnabled();
  await expect(slot(other, "auto-previous")).toHaveCount(0);
  await elsewhere.close();
});

test("遊んでいる途中でファイルを開くと、いまの街を「自動保存（前の街）」に残す", async ({
  page,
  game,
}) => {
  await game.open(WITHOUT_UTILITIES, 4, UNTIL_HOMES);
  const hud = page.locator("#hud");
  const before = (await hud.getAttribute("data-money")) ?? "";
  const file = await downloadCity(page, game);
  await page.keyboard.press("Escape");
  await pickTool(page, "road-Small");
  await game.clickTile(34, 20);
  const { outcome } = await game.outcomeOf(() => game.clickTile(34, 32));
  expect(outcome).toBe("Applied");
  await page.keyboard.press("Escape");
  await expect(hud).not.toHaveAttribute("data-money", before);
  const money = (await hud.getAttribute("data-money")) ?? "";
  await openHudDetails(page);
  await game.saveOpen.click();
  await chooseFile(page, "#save-open-file", file);
  await expect(game.saveOpen).toHaveAttribute("data-loaded-money", before);
  await expect(game.saveOpen).toHaveAttribute("data-last-slot", "auto");
  // 開いただけのファイルの街は退避しないので、続けて開いても、遊んでいた街が残る
  await openHudDetails(page);
  await game.saveOpen.click();
  await page.evaluate(() => {
    document.body.dataset.beforeReload = "";
  });
  await chooseFile(page, "#save-open-file", file);
  await expect(page.locator("body[data-before-reload]")).toHaveCount(0);
  await expect(game.saveOpen).toHaveAttribute("data-loaded-money", before);
  await expect(game.saveOpen).toHaveAttribute("data-last-slot", "auto");
  await page.reload();
  // 開いた直後の自動保存にも、ファイルに入っていた街の絵が付く
  await expect(slot(page, "auto").locator(".save-picture img")).toHaveJSProperty(
    "naturalWidth",
    320,
  );
  await game.openSlot("auto-previous");
  await expect(game.saveOpen).toHaveAttribute("data-loaded-money", money);
});

test("始めの画面からもファイルの街を開ける", async ({ page, game }) => {
  const save = buildCity(WITHOUT_UTILITIES, UNTIL_HOMES);
  await game.load(save);
  await game.pause();
  const file = await downloadCity(page, game);
  await page.reload();
  await chooseFile(page, "#start-file", file);
  await expect(game.saveOpen).toHaveAttribute("data-from-state", "true");
  await expect(startDialog(page)).not.toHaveAttribute("open");
});

test("街の状態の版が古いファイルは、記録から作り直して開く", async ({ page, game }) => {
  await game.load(buildCity(WITHOUT_UTILITIES, UNTIL_HOMES));
  await game.pause();
  const plain = gunzipSync(readFileSync(await downloadCity(page, game)));
  // 見出しは 16 バイト目から始まり、その長さは 12 バイト目にある。街の状態は、いちばん後ろにある
  const header = JSON.parse(plain.subarray(16, 16 + plain.readUInt32LE(12)).toString("utf8"));
  const version = plain.length - header.stateBytes + 8;
  plain.writeUInt32LE(plain.readUInt32LE(version) - 1, version);
  const old = { name: "old.chizu", mimeType: "", buffer: gzipSync(plain) };
  await page.reload();
  await chooseFile(page, "#start-file", old);
  await expect(game.saveOpen).toHaveAttribute("data-from-state", "false");
  await expect(game.saveOpen).toHaveAttribute("data-loaded-hash", header.meta.stateHash);
});

test("自動保存を持たないタブでは、保存の画面を開くたびに、いまの街を残さないことを確かめる", async ({
  page,
  game,
  context,
}) => {
  await game.start();
  const second = await context.newPage();
  await drawSlowly(second);
  await second.goto(page.url());
  await expect(second.locator("#hud")).toHaveAttribute("data-tick", /./);
  await openHudDetails(second);
  const button = second.locator("#save-open-file");
  for (let i = 0; i < 2; i++) {
    await second.locator("#save-open").click();
    await expect(button).not.toHaveAttribute("data-armed");
    await button.click();
    await expect(button).toHaveAttribute("data-armed", "");
    await second.keyboard.press("Escape");
  }
});

test("街のファイルでないファイルは、理由を示して断り、いまの街を続ける", async ({ page, game }) => {
  await game.start();
  await openHudDetails(page);
  await game.saveOpen.click();
  const memo = { name: "memo.txt", mimeType: "text/plain", buffer: Buffer.from("メモ") };
  await chooseFile(page, "#save-open-file", memo);
  await expect(page.locator("#save-dialog")).toContainText("街のファイルではない");
  await expect(page.locator("#save-open-file")).toBeEnabled();
});
