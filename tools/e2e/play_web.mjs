// Plays the web frontend of the Python repository against `gomoku-api`.
//
//   node tools/e2e/play_web.mjs ../gomoku/web [OUT]
//
// The argument is the `web/` directory of a checkout, after `pnpm install`.
// Vite and Playwright come from its node_modules; nothing there is changed.
// Screenshots go to OUT, by default target/e2e. PW_CHROMIUM_PATH names an
// installed Chromium, if Playwright's own is not installed.
//
// Exit status 0: every check passed. See "Play in the browser" in README.md.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";

const repository = fileURLToPath(new URL("../..", import.meta.url));
const [webArg, outArg] = process.argv.slice(2);
if (!webArg) {
  console.error("usage: node tools/e2e/play_web.mjs WEB_DIRECTORY [OUT]");
  process.exit(2);
}
const web = path.resolve(webArg);
const out = path.resolve(outArg ?? path.join(repository, "target/e2e"));

const require = createRequire(path.join(web, "package.json"));
let playwright;
let vite;
try {
  playwright = require("@playwright/test");
  vite = await import(pathToFileURL(require.resolve("vite")));
} catch (error) {
  if (error.code !== "MODULE_NOT_FOUND") throw error;
  console.error(`Playwright or Vite is missing in ${web}: is it the frontend's web/ directory, after \`pnpm install\`?`);
  process.exit(2);
}
const { chromium, expect } = playwright;

/** Longest wait for a move: the server's limit of 10 s for a search, and some more. */
const MOVE_TIMEOUT = 30_000;
/** The "human": weak, so that a game ends, but it blocks and wins when it can. */
const HUMAN = { brain: "negamax", brain_overrides: { depth: 1 } };
/** `[api] rate_limit_compute` in the repository's gomoku.toml. */
const MOVES_PER_MINUTE = 30;
const SIZE = 15;
const BLACK = 1;
const WHITE = 2;

/**
 * Settings the dialog has no field for: their schema is a reference to a
 * string type, in Python's API too, and the page takes a reference for a
 * group of settings.
 */
const WITHOUT_FIELD = ["evaluator", "move_generator"];

// Cleaning up when the process exits, and exiting on a signal before Vite's
// and Playwright's own handlers, leaves nothing behind in any case.
// Playwright stops the browser in the same way.
const cleanups = [];
process.on("exit", () => {
  for (const cleanup of cleanups.reverse()) cleanup();
});
process.once("SIGINT", () => process.exit(130));
process.once("SIGTERM", () => process.exit(143));

/** `gomoku-api` with the settings in `config`; its address. */
async function startApi(config) {
  const child = spawn(path.join(repository, "target/release/gomoku-api"), ["--port", "0"], {
    env: { ...process.env, GOMOKU_CONFIG: config },
    stdio: ["ignore", "pipe", "inherit"],
  });
  cleanups.push(() => child.kill("SIGKILL"));
  for await (const line of createInterface({ input: child.stdout })) {
    const address = line.match(/^Listening on (http:\S+)$/)?.[1];
    assert(address, `unexpected output of gomoku-api: ${line}`);
    return address;
  }
  throw new Error("gomoku-api did not start");
}

/** The frontend's development server, with `api` behind `/api`; its address. */
async function startWeb(api, cacheDir) {
  process.env.API_TARGET = api; // read by the frontend's vite.config.ts
  const server = await vite.createServer({
    root: web,
    configFile: path.join(web, "vite.config.ts"),
    cacheDir,
    logLevel: "error",
    server: { host: "127.0.0.1", port: 0, strictPort: true },
  });
  await server.listen();
  return server.resolvedUrls.local[0];
}

async function postMove(api, body) {
  const response = await fetch(`${api}/v1/move`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  assert.equal(response.status, 200, `${await response.clone().text()}`);
  return (await response.json()).move;
}

async function getJson(url) {
  const response = await fetch(url);
  assert.equal(response.status, 200, url);
  return response.json();
}

/**
 * Runs `run` on a new page (with its own storage) and returns its result.
 *
 * `run` also gets `moves`, the replies to the page's move requests. It fails
 * at once on what must not happen: a status of 400 or more that is not in
 * `allowed`, a failed request, an exception, or an error in the console.
 */
async function withPage(browser, url, run, allowed = []) {
  const context = await browser.newContext({ locale: "en-US", viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  const moves = [];
  const problems = [];
  const firstProblem = Promise.withResolvers();
  firstProblem.promise.catch(() => {}); // also when it comes after `run`
  const report = (problem) => {
    problems.push(problem);
    firstProblem.reject(new Error("the page has a problem"));
  };
  page.on("pageerror", (error) => report(`exception: ${error}`));
  page.on("console", (message) => {
    // The browser itself reports a reply such as 429 here.
    const expected = allowed.some((status) => message.text().includes(`status of ${status}`));
    if (message.type() === "error" && !expected) report(`console: ${message.text()}`);
  });
  page.on("requestfailed", (request) => report(`failed: ${request.url()} ${request.failure()?.errorText}`));
  page.on("response", async (response) => {
    const status = response.status();
    const { pathname } = new URL(response.url());
    if (status >= 400 && !allowed.includes(status)) report(`status ${status}: ${pathname}`);
    if (pathname !== "/api/v1/move") return;
    try {
      moves.push({ status, request: response.request().postDataJSON(), reply: await response.json() });
    } catch (error) {
      report(`status ${status}: ${pathname}: ${error}`);
    }
  });
  try {
    const work = async () => {
      await page.goto(url);
      return run(page, moves);
    };
    const result = await Promise.race([work(), firstProblem.promise]);
    assert.deepEqual(problems, []);
    return result;
  } catch (error) {
    const last = moves.length > 0 ? JSON.stringify(moves.at(-1).reply) : "none";
    error.stack = [...problems, `last reply to a move request: ${last}`, error.stack].join("\n");
    throw error;
  } finally {
    await context.close();
  }
}

const visibleButton = (page, name) => page.getByRole("button", { name }).filter({ visible: true }).first();
const moveItems = (page) =>
  page.getByRole("list", { name: "Moves" }).filter({ visible: true }).getByRole("listitem");
const screenshot = (page, name) => page.screenshot({ path: path.join(out, `${name}.png`), animations: "disabled" });

/** Starts a game of `black` against `white`: "Human" or the label of a level. */
async function startGame(page, black, white) {
  await visibleButton(page, "New game").click();
  const dialog = page.getByRole("dialog");
  for (const [colour, player] of [
    [/Black/, black],
    [/White/, white],
  ]) {
    const group = dialog.getByRole("group", { name: colour });
    await group.getByText(player === "Human" ? "Human" : "Computer", { exact: true }).click();
    if (player !== "Human") await group.getByText(player, { exact: true }).click();
  }
  await dialog.getByRole("button", { name: "Start" }).click();
  await expect(dialog).toBeHidden();
}

/** Clicks the point (row, col): the board has a margin of one cell width around the lines. */
async function clickPoint(page, { row, col }) {
  const box = await page.getByRole("application").boundingBox();
  assert(box, "the board is not visible");
  const at = (index) => (1 + index) / (SIZE + 1);
  await page.mouse.click(box.x + at(col) * box.width, box.y + at(row) * box.height);
}

/** Whether the stone at (row, col) is in a line of five or more. */
function wins(grid, { row, col }) {
  const stone = grid[row][col];
  return [
    [0, 1],
    [1, 0],
    [1, 1],
    [1, -1],
  ].some(([dr, dc]) => {
    const run = (sign) => {
      let n = 0;
      while (grid[row + sign * (n + 1) * dr]?.[col + sign * (n + 1) * dc] === stone) n++;
      return n;
    };
    return run(1) + 1 + run(-1) >= 5;
  });
}

/** A whole game on a level, human against computer, the human with `colour`. */
async function playGame(page, moves, api, level, label, colour) {
  await startGame(page, ...(colour === BLACK ? ["Human", label] : [label, "Human"]));
  const grid = Array.from({ length: SIZE }, () => Array(SIZE).fill(0));
  let played = 0;
  let result;
  while (!result) {
    const side = played % 2 === 0 ? BLACK : WHITE;
    let move;
    if (side === colour) {
      move = await postMove(api, { board: { size: SIZE, grid }, side_to_move: side, ...HUMAN });
      await clickPoint(page, move);
    }
    played++;
    // Not the exact number: the computer may have replied to a click already.
    await expect(moveItems(page).nth(played - 1)).toBeVisible({ timeout: MOVE_TIMEOUT });
    if (side !== colour) {
      await expect.poll(() => moves.length).toBe(Math.ceil((colour === BLACK ? played - 1 : played) / 2));
      const { request, reply } = moves.at(-1);
      assert.equal(request.brain, level.brain);
      assert.deepEqual(request.brain_overrides, level.overrides);
      assert.deepEqual(request.board.grid, grid, "the page and the script have different boards");
      assert.equal(request.side_to_move, side);
      move = reply.move;
    }
    assert.equal(grid[move.row][move.col], 0, "a move to an occupied point");
    grid[move.row][move.col] = side;
    if (wins(grid, move)) result = side === colour ? "You won!" : "The computer won";
    else if (played === SIZE * SIZE) result = "Draw — the board is full";
  }
  await expect(page.getByTestId("game-status")).toHaveText(result);
  await expect(page.getByTestId("stone")).toHaveCount(played);
  if (!result.startsWith("Draw")) assert((await page.getByTestId("winning-stone").count()) >= 5);
  await screenshot(page, `game-${level.id}`);
  return `${result} after ${played} moves`;
}

/** The settings in `value` that are not objects, with their paths. */
function leaves(value, prefix = []) {
  if (value === null || typeof value !== "object") return [[prefix, value]];
  return Object.entries(value).flatMap(([key, inner]) => leaves(inner, [...prefix, key]));
}

const openLevels = async (page, label) => {
  await page.getByRole("button", { name: "Difficulty levels" }).click();
  const dialog = page.getByRole("dialog", { name: "Difficulty levels" });
  await dialog.getByRole("tab", { name: label }).click();
  return dialog;
};

/**
 * The Level settings dialog of a level: it shows every setting of the
 * server, and `value` for the setting `changed` gets into the next move
 * request, also after a reload.
 */
async function checkSettings(page, moves, api, level, label, changed, value) {
  const { settings } = await getJson(`${api}/v1/brains/${level.brain}/settings`);
  let dialog = await openLevels(page, label);
  await expect(dialog.getByLabel("Algorithm")).toHaveValue(level.brain);
  const shown = new Set();
  const unset = [];
  for (const [name, serverValue] of leaves({ ...settings, ...level.overrides })) {
    const id = `param-${name.join("-")}`;
    // An unset group (`fallback`) shows the defaults of its schema instead.
    if (serverValue === null) unset.push(id);
    if (serverValue === null || WITHOUT_FIELD.includes(name.at(-1))) continue;
    await expect(dialog.locator(`#${id}`), name.join(".")).toHaveValue(String(serverValue));
    shown.add(id);
  }
  assert(shown.size > 0);
  const fields = await dialog.locator("[id^=param-]").evaluateAll((elements) => elements.map(({ id }) => id));
  const extra = fields.filter((id) => !shown.has(id) && !unset.some((group) => id.startsWith(group)));
  assert.deepEqual(extra, [], "fields without a value from the server");

  const input = dialog.locator(`#param-${changed.join("-")}`);
  const group = dialog.getByTestId(`group-${changed[0]}`);
  if (changed.length > 1) await group.locator("summary").click();
  assert.notEqual(await input.inputValue(), String(value), "the check needs another value");
  if (typeof value === "boolean") await input.selectOption(String(value));
  else await input.fill(String(value));
  await expect(dialog.getByTestId(`param-${changed.join("-")}`)).toHaveAttribute("data-changed", "true");
  await screenshot(page, `settings-${level.id}`);
  await dialog.getByRole("button", { name: "Close" }).click();

  await page.reload();
  dialog = await openLevels(page, label);
  await expect(dialog.locator(`#param-${changed.join("-")}`)).toHaveValue(String(value));
  await dialog.getByRole("button", { name: "Close" }).click();

  // A setting in a group is sent with its whole group.
  const [top, ...inner] = changed;
  const expected = { ...level.overrides, [top]: value };
  if (inner.length > 0) {
    expected[top] = structuredClone(settings[top]);
    const last = inner.pop();
    inner.reduce((node, key) => node[key], expected[top])[last] = value;
  }
  await startGame(page, label, "Human");
  await expect(moveItems(page)).toHaveCount(1, { timeout: MOVE_TIMEOUT });
  await expect.poll(() => moves.length).toBe(1);
  assert.deepEqual(moves[0].request.brain_overrides, expected);
  return `${shown.size} settings shown; ${changed.join(".")} = ${value} sent`;
}

/** The page waits and goes on by itself when the default limit is used up. */
async function checkRateLimit(page, moves, api) {
  const board = { size: SIZE };
  for (let i = 0; i < MOVES_PER_MINUTE; i++) await postMove(api, { board, side_to_move: BLACK, brain: "random" });
  await startGame(page, "Easy", "Human");
  await expect(page.getByText("Too many requests.").filter({ visible: true }).first()).toBeVisible();
  await screenshot(page, "rate-limit");
  assert.equal(moves[0].status, 429);
  await expect(moveItems(page)).toHaveCount(1, { timeout: 90_000 });
  await expect.poll(() => moves.length).toBe(2);
  assert.equal(moves[1].status, 200);
  return "429, then a move without a click";
}

async function main() {
  mkdirSync(out, { recursive: true });
  execFileSync("cargo", ["build", "--release", "--locked", "-p", "gomoku-api"], { cwd: repository, stdio: "inherit" });

  const temporary = mkdtempSync(path.join(tmpdir(), "gomoku-e2e-"));
  cleanups.push(() => rmSync(temporary, { recursive: true }));
  const config = path.join(repository, "gomoku.toml");
  const unlimited = path.join(temporary, "gomoku.toml");
  const text = readFileSync(config, "utf8");
  assert(text.includes(`\nrate_limit_compute = "${MOVES_PER_MINUTE}/minute"\n`), "another limit in gomoku.toml");
  writeFileSync(unlimited, text.replace(/^(rate_limit_\w+) = .*$/gm, '$1 = ""'));

  const api = await startApi(unlimited);
  const url = await startWeb(api, path.join(temporary, "vite-unlimited"));
  const limitedApi = await startApi(config);
  const limitedUrl = await startWeb(limitedApi, path.join(temporary, "vite-limited"));
  const browser = await chromium.launch({ executablePath: process.env.PW_CHROMIUM_PATH || undefined });

  const { levels } = await getJson(`${url}config/config.json`);
  const texts = await getJson(`${url}locales/en.json`);
  const label = (id) => texts.levels[id].label;

  let failed = false;
  const check = async (name, run) => {
    const start = Date.now();
    const outcome = await run().then(
      (text) => `ok    ${name}: ${text}`,
      (error) => {
        failed = true;
        return `FAIL  ${name}: ${error.stack}`;
      },
    );
    console.log(`${outcome} (${((Date.now() - start) / 1000).toFixed(1)} s)`);
  };

  // Mostly waiting, so beside the others.
  const rateLimit = check("rate limit", () =>
    withPage(browser, limitedUrl, (page, moves) => checkRateLimit(page, moves, limitedApi), [429]),
  );
  for (const [index, level] of levels.entries()) {
    const colour = index % 2 === 0 ? BLACK : WHITE;
    const name = `game on ${label(level.id)}, human ${colour === BLACK ? "black" : "white"}`;
    await check(name, () =>
      withPage(browser, url, (page, moves) => playGame(page, moves, api, level, label(level.id), colour)),
    );
  }
  for (const [brain, setting, value] of [
    ["negamax", ["depth"], 1],
    ["alphabeta", ["max_candidates"], 7],
    ["threat", ["threats", "own", "fours"], false],
  ]) {
    const level = levels.findLast((level) => level.brain === brain);
    assert(level, `no level plays ${brain}`);
    await check(`settings of ${label(level.id)} (${brain})`, () =>
      withPage(browser, url, (page, moves) =>
        checkSettings(page, moves, api, level, label(level.id), setting, value),
      ),
    );
  }
  await rateLimit;
  console.log(`Screenshots: ${out}`);
  return failed ? 1 : 0;
}

main().then(
  (status) => process.exit(status),
  (error) => {
    console.error(error);
    process.exit(1);
  },
);
