// Drives the Nextcloud AIO interface through a first start, as an admin
// would by hand (README, "How to use this?"): sign in with the passphrase
// AIO generated, submit the domain, keep the optional containers at their
// defaults, "Download and start containers", and wait until AIO says the
// containers run. Untimed: it is the product's install, not a measurement.
//
//   node aio-interface.mjs DOMAIN [TIMEOUT_S]
//
// Playwright comes from bench/client (npm ci there).
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const require = createRequire(join(HERE, "..", "..", "client", "package.json"));
const { chromium } = require("playwright");

const domain = process.argv[2];
const timeoutS = Number(process.argv[3] || 3600);
if (!domain) {
  console.error("usage: aio-interface.mjs DOMAIN [TIMEOUT_S]");
  process.exit(2);
}
const AIO = "https://127.0.0.1:8080";
const config = () =>
  JSON.parse(
    execFileSync("docker", ["exec", "nextcloud-aio-mastercontainer", "cat", "/mnt/docker-aio-config/data/configuration.json"], {
      stdio: ["ignore", "pipe", "ignore"],
    }).toString(),
  );

const log = (m) => console.error(`aio-interface: ${m}`);
const browser = await chromium.launch();
try {
  const context = await browser.newContext({ ignoreHTTPSErrors: true });
  const page = await context.newPage();
  // The passphrase is made when /setup is first shown, shown there once,
  // and kept in AIO's configuration.
  for (let i = 0; i < 60; i++) {
    try {
      await page.goto(`${AIO}/setup`);
      break;
    } catch {
      await page.waitForTimeout(2000);
    }
  }
  let passphrase = "";
  for (let i = 0; i < 60 && !passphrase; i++) {
    try {
      passphrase = config().password || "";
    } catch {
      // not written yet
    }
    if (!passphrase) await page.waitForTimeout(2000);
  }
  if (!passphrase) throw new Error("no AIO passphrase in the mastercontainer's configuration");
  await page.goto(`${AIO}/login`);
  await page.fill("#master-password", passphrase);
  await Promise.all([page.waitForURL(/\/containers/), page.click('input[type="submit"][value="Log in"]')]);
  log("signed in to the AIO interface");

  await page.fill("#domain", domain);
  await page.click('input[type="submit"][value="Submit domain"]');
  await page.waitForSelector('input[type="submit"][value="Download and start containers"]');
  const c = config();
  log(`domain ${domain}; optional containers at their defaults: ${Object.entries(c)
    .filter(([k, v]) => /^is.*Enabled$/.test(k) && v === true)
    .map(([k]) => k.replace(/^is|Enabled$/g, ""))
    .join(", ")}; office suite ${c.officeSuite || "none"}`);

  await page.click('input[type="submit"][value="Download and start containers"]');
  log("starting the containers");
  const t0 = Date.now();
  // Done when the Nextcloud and Apache containers run and are healthy and
  // the interface no longer says it is starting.
  for (;;) {
    if (Date.now() - t0 > timeoutS * 1000) throw new Error(`AIO did not start within ${timeoutS} s`);
    await page.waitForTimeout(10_000);
    const health = (name) => {
      try {
        return execFileSync("docker", ["inspect", "-f", "{{.State.Health.Status}}", name], { stdio: ["ignore", "pipe", "ignore"] })
          .toString()
          .trim();
      } catch {
        return "";
      }
    };
    if (health("nextcloud-aio-nextcloud") !== "healthy" || health("nextcloud-aio-apache") !== "healthy") continue;
    try {
      await page.goto(`${AIO}/containers`);
      const text = await page.innerText("body");
      if (/Initial Nextcloud password/i.test(text) && !/Starting|Please wait|Pulling/i.test(text)) break;
    } catch {}
  }
  log(`containers up after ${Math.round((Date.now() - t0) / 1000)} s`);
} finally {
  await browser.close();
}
