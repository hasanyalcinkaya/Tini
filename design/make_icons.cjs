// Draws Tini's app icon and tray icons from the mark in design/brand.
//
//   node design/make_icons.cjs            (needs Playwright with Chromium)
//   npx tauri icon design/icon-source.png (makes every app icon size from it)
//
// Writes design/icon-source.png, src-tauri/icons/tray.png (Windows: a purple
// tile with the white mark, readable on light and dark taskbars) and
// src-tauri/icons/tray-template.png (macOS: a black mark the menu bar tints),
// and src-tauri/assets/tini-picks-cover.jpg (the Tini Picks playlist cover).
const fs = require("fs");
const path = require("path");
const { chromium } = require("playwright");

const BRAND = "#6003BE";
const root = path.join(__dirname, "..");
const mark = fs.readFileSync(path.join(__dirname, "brand", "tini-mark.svg"), "utf8");

/** The mark, recoloured, `width` px wide, centred in a `size` px square. */
function page(size, { tile, color, width, radius, inset = 0 }) {
  const svg = mark.replace(/fill="#6003BE"/g, `fill="${color}"`).replace(/width="\d+" height="\d+"/, `width="${width}"`);
  const bg = tile ? `background:${BRAND};border-radius:${radius}px;` : "";
  return `<html><body style="margin:0;background:transparent">
    <div style="position:absolute;inset:${inset}px;${bg}display:flex;align-items:center;justify-content:center">${svg}</div>
  </body></html>`;
}

async function render(browser, file, size, opts) {
  const p = await browser.newPage({ viewport: { width: size, height: size } });
  await p.setContent(page(size, opts));
  const jpeg = file.endsWith(".jpg");
  await p.screenshot({ path: file, omitBackground: !jpeg, ...(jpeg ? { type: "jpeg", quality: 90 } : {}) });
  await p.close();
}

(async () => {
  const browser = await chromium.launch();
  // App icon: a rounded purple tile, the mark at 60% of its width.
  await render(browser, path.join(__dirname, "icon-source.png"), 1024, { tile: true, color: "#ffffff", width: 538, radius: 200, inset: 64 });
  // Tray: little room, so the tile fills the square and the mark is larger.
  await render(browser, path.join(root, "src-tauri/icons/tray.png"), 64, { tile: true, color: "#ffffff", width: 44, radius: 14, inset: 2 });
  await render(browser, path.join(root, "src-tauri/icons/tray-template.png"), 64, { tile: false, color: "#000000", width: 60 });
  // Playlist cover: Spotify shows it square, so the purple fills it.
  fs.mkdirSync(path.join(root, "src-tauri/assets"), { recursive: true });
  await render(browser, path.join(root, "src-tauri/assets/tini-picks-cover.jpg"), 640, { tile: true, color: "#ffffff", width: 352, radius: 0 });
  await browser.close();
})();
