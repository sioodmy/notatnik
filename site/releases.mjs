// The app publishes independent desktop and mobile prereleases. GitHub's
// /releases/latest link skips prereleases, so resolve each platform at build time.
import { readFileSync, writeFileSync } from "node:fs";
const html = new URL("./dist/index.html", import.meta.url);
const releases = JSON.parse(readFileSync(0, "utf8"))
  .filter((r) => !r.draft)
  .sort((a, b) => Date.parse(b.published_at) - Date.parse(a.published_at));
const assets = releases.flatMap((r) => r.assets).filter((a) => a.state === "uploaded");
const page = readFileSync(html, "utf8").replace(
  /https:\/\/github\.com\/sioodmy\/notatnik\/releases\/download\/[\w-]+\/([\w.-]+)/g,
  (url, name) => {
    const valid = name === "sputnik-desktop.zip" ? [name, "sputnik-desktop-setup.exe"] : [name];
    const asset = assets.find((a) => valid.includes(a.name));
    if (!asset) return url;
    const download = asset.browser_download_url;
    if (!/^https:\/\/github\.com\/sioodmy\/notatnik\/releases\/download\/[\w.-]+\/[\w.-]+$/.test(download))
      throw Error("Unexpected release URL");
    return download;
  },
);
writeFileSync(
  html,
  page.includes("sputnik-desktop-setup.exe") ? page.replace("x64 · ZIP", "x64 · EXE") : page,
);
