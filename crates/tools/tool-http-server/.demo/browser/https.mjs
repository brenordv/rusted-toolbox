// The https browser clip. It serves the sample site with https on 127.0.0.1, records a
// headless Chromium walking it (the listing, a folder, a photo, two rows ticked, "Download
// selected as .zip"), saves the video as https.webm in the working folder, and checks that the
// download arrived as a non-empty .zip.
//
// Needs DEMO_BIN (the folder with the built https), DEMO_HOME (the server's home), and
// DEMO_BROWSER_DEPS (the folder holding the pinned playwright package). Exit codes: 20 port
// busy, 21 server start, 22 step, 23 server exit, 24 browser, 2 a missing variable, and 1 for
// an error none of those cover, as Node exits on an uncaught one (Node keeps 1-14 for its own
// failures). The first failure sets the exit code.

import { spawn } from "node:child_process";
import { rename, stat } from "node:fs/promises";
import { createRequire } from "node:module";
import { connect } from "node:net";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const SERVE = ["https", "-a", "site", "--port", "4319"];
const HOST = "127.0.0.1";
const PORT = Number(SERVE[SERVE.indexOf("--port") + 1]);
const BASE_URL = `http://${HOST}:${PORT}`;
const VIEWPORT = { width: 1280, height: 800 };
const VIDEO_FILE = "https.webm";
const READY_TIMEOUT_MS = 10_000;
const STOP_TIMEOUT_MS = 10_000;
const EXIT = { portBusy: 20, serverStart: 21, step: 22, serverExit: 23, browser: 24 };

let exitCode = 0;

function fail(code, message) {
  if (exitCode === 0) {
    exitCode = code;
  }
  console.error(`https.mjs: ${message}`);
}

function requireEnv(name) {
  const value = process.env[name];
  if (!value) {
    console.error(`https.mjs: ${name} is not set`);
    process.exit(2);
  }
  return value;
}

/** Resolves true when something accepts a connection on the clip's port within a second. */
function portAnswers() {
  return new Promise((resolve) => {
    const socket = connect({ host: HOST, port: PORT });
    socket.setTimeout(1_000);
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("timeout", () => {
      socket.destroy();
      resolve(false);
    });
    socket.once("error", () => resolve(false));
  });
}

/**
 * Starts https in the working folder with an explicit environment. The child stays in this
 * process group, so a timeout that kills the group stops it too.
 */
function startServer(bin, home) {
  const child = spawn(join(bin, SERVE[0]), SERVE.slice(1), {
    env: {
      PATH: process.env.PATH ?? "/usr/bin:/bin",
      HOME: home,
      LANG: process.env.LANG ?? "C.UTF-8",
      TZ: "UTC",
    },
    stdio: ["ignore", "inherit", "inherit"],
  });
  const exited = new Promise((resolve) => {
    child.once("exit", (code, signal) => resolve({ code, signal }));
    child.once("error", (error) => resolve({ error }));
  });
  return { child, exited };
}

/**
 * Resolves true once the server is still running and answers on its port. https prints its
 * banner before it binds, so the banner can't be the signal.
 */
async function waitReady(server) {
  let gone = false;
  server.exited.then(() => {
    gone = true;
  });
  const deadline = Date.now() + READY_TIMEOUT_MS;
  while (Date.now() < deadline && !gone) {
    if (await portAnswers()) {
      return !gone;
    }
    await sleep(200);
  }
  return false;
}

/** Stops the server with SIGINT, then SIGKILL after 10 s; returns a problem or null. */
async function stopServer(server) {
  if (server.child.exitCode === null && server.child.signalCode === null) {
    server.child.kill("SIGINT");
  }
  const result = await Promise.race([server.exited, sleep(STOP_TIMEOUT_MS).then(() => null)]);
  if (result === null) {
    server.child.kill("SIGKILL");
    await server.exited;
    return "didn't stop within 10 s of SIGINT and was killed";
  }
  if (result.error) {
    return `couldn't start: ${result.error.message}`;
  }
  if (result.code !== 0) {
    return `exited with ${result.code ?? result.signal}`;
  }
  return null;
}

function hold(page, ms) {
  return page.waitForTimeout(ms);
}

async function walk(page) {
  await page.goto(`${BASE_URL}/`);
  await page.getByRole("heading", { name: "Index of /", exact: true }).waitFor();
  // A page video starts at the first frame Chromium sends, and Chromium sends frames only
  // when the page repaints. Hovering down the rows repaints them (and shows where the
  // pointer is, which the video doesn't draw), so the opening listing is in the video.
  await hold(page, 600);
  await page.locator("a.directory", { hasText: "notes" }).hover();
  await hold(page, 600);
  await page.locator("a.directory", { hasText: "reports" }).hover();
  await hold(page, 600);

  await page.locator("a.directory", { hasText: "photos" }).click();
  await page.getByRole("heading", { name: /^Index of \/photos\/?$/ }).waitFor();
  await hold(page, 1_200);

  await page.locator("a.file", { hasText: "sunset.png" }).click();
  await page.locator("img").waitFor();
  await hold(page, 1_500);

  await page.goBack();
  await page.locator("a.directory", { hasText: ".." }).click();
  await page.getByRole("heading", { name: "Index of /", exact: true }).waitFor();
  await hold(page, 800);

  await page.locator('input[name="pick"][value="notes"]').check();
  await page.locator('input[name="pick"][value="reports"]').check();
  await hold(page, 1_000);

  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: /Download selected as \.zip/ }).click(),
  ]);
  const { size } = await stat(await download.path());
  if (!download.suggestedFilename().endsWith(".zip") || size === 0) {
    throw new Error(`the download was ${download.suggestedFilename()} (${size} bytes)`);
  }
  await hold(page, 2_500);
}

async function record(chromium) {
  let browser;
  try {
    browser = await chromium.launch({ slowMo: 250 });
  } catch (error) {
    fail(EXIT.browser, `couldn't launch Chromium: ${error.message}`);
    return;
  }
  try {
    // A first page load without a video warms Chromium up, so the recorded page's first
    // frames arrive as soon as it paints.
    const warmup = await browser.newPage();
    await warmup.goto(`${BASE_URL}/`);
    await warmup.close();

    const context = await browser.newContext({
      viewport: VIEWPORT,
      recordVideo: { dir: "video", size: VIEWPORT },
      acceptDownloads: true,
    });
    const page = await context.newPage();
    try {
      await walk(page);
    } catch (error) {
      fail(EXIT.step, error.message);
      // Best-effort: the failure is already recorded; the screenshot only shows where it stopped.
      await page.screenshot({ path: "failed-step.png" }).catch((shotError) => {
        console.error(`https.mjs: couldn't save failed-step.png: ${shotError.message}`);
      });
    }
    const video = page.video();
    await context.close();
    if (video) {
      await rename(await video.path(), VIDEO_FILE);
    }
  } catch (error) {
    fail(EXIT.browser, error.message);
  } finally {
    await browser.close();
  }
}

async function main() {
  const bin = requireEnv("DEMO_BIN");
  const home = requireEnv("DEMO_HOME");
  const deps = requireEnv("DEMO_BROWSER_DEPS");
  const { chromium } = createRequire(join(deps, "package.json"))("playwright");

  if (await portAnswers()) {
    fail(EXIT.portBusy, `something already answers on ${HOST}:${PORT}`);
    return;
  }
  const server = startServer(bin, home);
  try {
    if (!(await waitReady(server))) {
      fail(EXIT.serverStart, `https didn't answer on ${HOST}:${PORT} within 10 s`);
      return;
    }
    await record(chromium);
  } finally {
    const problem = await stopServer(server);
    if (problem) {
      fail(EXIT.serverExit, `https ${problem}`);
    }
  }
}

main()
  .catch((error) => fail(1, error.stack ?? String(error)))
  .finally(() => process.exit(exitCode));
