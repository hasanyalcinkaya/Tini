import "./theme.css";
import "./card.css";
import "./mini.css";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, artists, NowPlaying, openTrack } from "./api";
import { icons } from "./icons";

const $ = (id: string) => document.getElementById(id)!;
$("prev").innerHTML = icons.prev;
$("next").innerHTML = icons.next;
$("add").innerHTML = icons.plus;
$("cover").innerHTML = icons.note;
$("close").innerHTML = icons.close;

/** Set when the mouse moved with the button down: that was a drag, not a click. */
let dragged = false;

// The player moves when dragged from anywhere but its buttons. A plain click
// on the cover or title still opens the song.
document.querySelector(".card")!.addEventListener("mousedown", (e) => {
  const down = e as MouseEvent;
  if (down.button !== 0 || (down.target as Element).closest("button")) return;
  dragged = false;
  const move = (m: MouseEvent) => {
    if (Math.abs(m.screenX - down.screenX) + Math.abs(m.screenY - down.screenY) < 4) return;
    stop();
    dragged = true;
    getCurrentWindow().startDragging();
  };
  const stop = () => {
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", stop);
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", stop);
});

/** Runs `f` for a click, but not for the end of a drag. */
const onClick = (f: () => void) => () => {
  if (dragged) dragged = false;
  else f();
};

let now: NowPlaying | null = null;
let receivedAt = 0;
let signedIn = false;

function setCover(url: string | null) {
  const old = $("cover");
  if (url) {
    if (old instanceof HTMLImageElement && old.src === url) return;
    const img = document.createElement("img");
    img.id = "cover";
    img.className = "cover link";
    img.src = url;
    img.alt = "";
    img.title = "Open in Spotify";
    img.onclick = onClick(() => now?.track && openTrack(now.track));
    old.replaceWith(img);
  } else if (!old.classList.contains("placeholder")) {
    const div = document.createElement("div");
    div.id = "cover";
    div.className = "cover placeholder";
    div.innerHTML = icons.note;
    old.replaceWith(div);
  }
}

function render() {
  const t = now?.track ?? null;
  $("title").textContent = t ? t.title : "Tini";
  $("artist").textContent = t
    ? artists(t)
    : !signedIn
      ? "Not connected"
      : now?.error
        ? now.error
        : now?.unsupported
        ? "Playing something that isn't a song"
        : "Nothing playing";
  $("title").title = t?.title ?? "";
  $("artist").classList.toggle("is-error", !t && !!now?.error);
  $("artist").title = $("artist").textContent ?? "";
  setCover(t?.cover_url ?? null);
  $("toggle").innerHTML = now?.is_playing ? icons.pause : icons.play;
  ($("add") as HTMLButtonElement).disabled = !t;
  tick();
}

function tick() {
  const t = now?.track;
  const bar = $("bar");
  if (!t || !t.duration_ms) {
    bar.style.width = "0";
    return;
  }
  const elapsed = now!.is_playing ? Date.now() - receivedAt : 0;
  const pct = Math.min(1, (now!.progress_ms + elapsed) / t.duration_ms);
  bar.style.width = `${pct * 100}%`;
}
setInterval(tick, 500);

let errTimer: number | undefined;
function showError(e: unknown) {
  const box = $("err");
  box.textContent = String(e);
  box.classList.add("show");
  clearTimeout(errTimer);
  errTimer = window.setTimeout(() => box.classList.remove("show"), 3500);
}

async function control(action: "toggle" | "next" | "previous") {
  try {
    if (action === "toggle" && now) {
      now = { ...now, is_playing: !now.is_playing };
      render();
    }
    await api.player(action);
  } catch (e) {
    showError(e);
  }
}

$("prev").onclick = () => control("previous");
$("next").onclick = () => control("next");
$("toggle").onclick = () => control("toggle");
$("add").onclick = () => api.saveNow();
$("close").onclick = () => api.update({ show_mini: false });
$("title").onclick = onClick(() => (signedIn ? now?.track && openTrack(now.track) : api.openSettings("general")));

listen<NowPlaying>("now-playing", (e) => {
  now = e.payload;
  receivedAt = Date.now();
  render();
});
listen<boolean>("auth-changed", (e) => {
  signedIn = e.payload;
  render();
});

api.state().then((s) => {
  signedIn = s.signed_in;
  now = s.now;
  receivedAt = Date.now();
  render();
});
