import "./theme.css";
import "./settings.css";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  type Corner,
  type UpdateStatus,
  api,
  artists,
  el,
  eventToHotkey,
  sameHotkey,
  hotkeyKeys,
  NowPlaying,
  openTrack,
  PlaylistInfo,
  prettyHotkey,
  SavedSong,
  SaveTarget,
  ServiceId,
  ServiceInfo,
  Settings,
  Snapshot,
  SPOTIFY_DASHBOARD_URL,
  SPOTIFY_REDIRECT_URI,
  REPO_URL,
  SUPPORT_URL,
  Tab,
  timeAgo,
  usePlatform,
} from "./api";
import { brand } from "./brand";
import { icons } from "./icons";

const app = document.getElementById("app")!;
const tabsBar = document.getElementById("tabs")!;
const win = getCurrentWindow();

let snap!: Snapshot;
let tab: Tab = "history";
let history: SavedSong[] = [];
let playlists: PlaylistInfo[] | null = null;
let playlistError = "";
let loadingPlaylists = false;
let signingIn = false;
let signInError = "";
let clientIdError = "";
let recording = false;
let hotkeyError = "";
let autostart = false;
let autostartError = "";
let version = "";
let update: UpdateStatus = { state: "idle" };

const TABS: [Tab, string, string][] = [
  ["history", "History", icons.clock],
  ["general", "General", icons.gear],
  ["card", "Card", icons.card],
  ["howto", "How to", icons.help],
  ["about", "About", icons.heart],
];

// ---------- title bar ----------

document.getElementById("brand")!.innerHTML = brand.logo;
document.getElementById("minimize")!.innerHTML = icons.minimize;
document.getElementById("close")!.innerHTML = icons.close;
document.getElementById("minimize")!.onclick = () => win.minimize();
// Closing only hides the window; Tini stays in the tray.
document.getElementById("close")!.onclick = () => win.close();

// ---------- building blocks ----------

function row(title: string, hint: string | null, control: Node | null, cls = "row") {
  return el(
    "div",
    { class: cls },
    el("div", { class: "row-text" }, el("div", { class: "row-title" }, title), hint ? el("p", { class: "hint" }, hint) : null),
    control,
  );
}

function group(...rows: (Node | null)[]) {
  return el("div", { class: "group" }, ...rows);
}

function toggle(label: string, checked: boolean, onChange: (v: boolean) => void) {
  const input = el("input", { type: "checkbox", checked });
  input.setAttribute("aria-label", label);
  input.onchange = () => onChange(input.checked);
  return el("label", { class: "switch" }, input, el("span", {}));
}

function button(text: string, onClick: () => void, cls = "") {
  const b = el("button", { class: `button ${cls}` }, text);
  b.onclick = onClick;
  return b;
}

// ---------- tabs ----------

function historyTab() {
  if (!history.length) {
    const empty = el("div", { class: "empty" }, el("p", {}, "Songs you save with Tini show up here."));
    const how = el("p", {}, "Press ");
    how.append(hotkeyKeys(snap.settings.hotkey, snap.os), " while a song is playing, in any app.");
    empty.append(how);
    return [empty];
  }
  const list = el("ul", { class: "history" });
  for (const s of history) {
    const cover = s.cover_url
      ? el("img", { class: "cover", src: s.cover_url, alt: "" })
      : el("div", { class: "cover placeholder", innerHTML: icons.note });
    const item = el(
      "button",
      { class: "song", title: "Open in Spotify" },
      cover,
      el(
        "div",
        { class: "song-text" },
        el("div", { class: "song-title ellipsis" }, s.title),
        el("div", { class: "song-sub ellipsis" }, `${artists(s)} · ${s.saved_to}`),
      ),
      el("span", { class: "song-time" }, timeAgo(s.saved_at)),
    );
    item.onclick = () => openTrack(s);
    list.append(el("li", {}, item));
  }
  return [el("h2", {}, "Saved with Tini"), list];
}

function generalTab() {
  return [
    ...servicesSection(),
    ...shortcutSection(),
    el("h2", {}, "Startup"),
    group(
      row(
        "Open Tini when I log in",
        snap.os === "macos" ? "Tini starts quietly in the menu bar." : "Tini starts quietly in the tray.",
        toggle("Open Tini when I log in", autostart, async (v) => {
          autostartError = "";
          autostart = await api.setAutostart(v).catch(async (e) => {
            autostartError = String(e);
            return api.autostartEnabled().catch(() => false);
          });
          render();
        }),
      ),
    ),
    autostartError ? el("p", { class: "note err" }, autostartError) : null,
    el("p", { class: "note" }, `Closing this window keeps Tini running. Click the ${snap.os === "macos" ? "menu bar" : "tray"} icon to open it again.`),
  ];
}

/** Shown only when Tini can't read what's playing, so the user knows why. */
function errorLine(now: NowPlaying) {
  return now.error ? el("div", { class: "now err" }, `Can't read what's playing: ${now.error}`) : null;
}

/** Kept across renders so its spin can finish smoothly instead of snapping back. */
const refreshBtn = el("button", { class: "icon-btn refresh", innerHTML: icons.refresh });
refreshBtn.setAttribute("aria-label", "Refresh playlists");
refreshBtn.title = "Refresh playlists";
refreshBtn.onclick = () => loadPlaylists();
// When loading ends, let the current turn complete before stopping.
refreshBtn.addEventListener("animationiteration", () => !loadingPlaylists && refreshBtn.classList.remove("spinning"));

function refreshButton() {
  if (loadingPlaylists) refreshBtn.classList.add("spinning");
  refreshBtn.disabled = loadingPlaylists;
  return refreshBtn;
}

/** "Save songs to" for one service. Only Spotify has playlists so far. */
function targetSelect(service: ServiceInfo) {
  const select = el("select", { disabled: !service.signed_in });
  select.setAttribute("aria-label", `Save ${service.name} songs to`);
  select.append(el("option", { value: "tini_playlist" }, "Tini Picks"), el("option", { value: "liked" }, "Liked Songs"));
  const t = snap.settings.targets[service.id] ?? { kind: "tini_playlist" };
  if (playlists) {
    const g = el("optgroup", { label: "Your playlists" });
    for (const p of playlists) g.append(el("option", { value: `playlist:${p.id}` }, p.name));
    select.append(g);
  } else if (t.kind === "playlist") {
    select.append(el("option", { value: `playlist:${t.id}` }, t.name));
  }
  select.value = t.kind === "playlist" ? `playlist:${t.id}` : t.kind;
  select.onchange = async () => {
    const v = select.value;
    let target: SaveTarget;
    if (v === "tini_playlist" || v === "liked") target = { kind: v };
    else {
      const id = v.slice("playlist:".length);
      target = { kind: "playlist", id, name: playlists?.find((x) => x.id === id)?.name ?? "Playlist" };
    }
    snap.settings = await api.update({ target: { service: service.id, target } });
  };
  return select;
}

// ---------- Spotify setup: each person uses their own Spotify app ----------

/** Kept across renders so what's typed survives a re-render. */
const clientIdInput = el("input", { type: "text", class: "client-id", placeholder: "Paste your Client ID", spellcheck: false });
clientIdInput.setAttribute("aria-label", "Spotify Client ID");
clientIdInput.addEventListener("keydown", (e) => e.key === "Enter" && saveClientId());

async function saveClientId() {
  clientIdError = "";
  try {
    snap.settings = await api.setClientId(clientIdInput.value);
    await refresh();
    openTab("general");
  } catch (e) {
    clientIdError = String(e);
    render();
  }
}

function copyButton(text: string) {
  const b = el("button", { class: "button copy" }, "Copy");
  b.onclick = async () => {
    await navigator.clipboard.writeText(text).catch(() => {});
    b.textContent = "Copied";
    b.classList.add("done");
    setTimeout(() => {
      b.textContent = "Copy";
      b.classList.remove("done");
    }, 1500);
  };
  return b;
}

function step(n: number, title: string, hint: string | null, ...controls: (Node | null)[]) {
  return el(
    "li",
    { class: "step" },
    el("span", { class: "step-n" }, String(n)),
    el("div", { class: "step-body" }, el("div", { class: "row-title" }, title), hint ? el("p", { class: "hint" }, hint) : null, ...controls),
  );
}

/** The steps to connect Tini to the user's own Spotify app. */
function spotifySetup() {
  const save = button("Save", saveClientId, "primary");
  const steps = el(
    "ol",
    { class: "steps" },
    step(
      1,
      "Create an app on the Spotify Developer Dashboard",
      "Sign in with your Spotify Premium account and choose Create app. Name and description can be anything; tick Web API.",
      el("div", { class: "inline" }, button("Open the dashboard", () => openUrl(SPOTIFY_DASHBOARD_URL).catch(() => {}))),
    ),
    step(
      2,
      "Add this Redirect URI to the app",
      null,
      el("div", { class: "inline" }, el("code", { class: "uri" }, SPOTIFY_REDIRECT_URI), copyButton(SPOTIFY_REDIRECT_URI)),
    ),
    step(
      3,
      "Add yourself under User Management",
      "In the app's Settings, open User Management and add your name and the e-mail of your Spotify account. Spotify asks for this even though the app is yours.",
    ),
    step(
      4,
      "Paste the app's Client ID",
      snap.services.find((x) => x.id === "spotify")?.signed_in
        ? "It's in the app's Settings, under Basic Information. Saving a different one disconnects Spotify until you connect again."
        : "It's in the app's Settings, under Basic Information.",
      el("div", { class: "inline" }, clientIdInput, save),
      clientIdError ? el("p", { class: "error" }, clientIdError) : null,
    ),
  );
  return el("div", { class: "setup" }, steps);
}

function clientIdRow() {
  const id = snap.settings.spotify_client_id ?? "";
  const change = el("button", { class: "link" }, "Change");
  change.onclick = () => {
    clientIdInput.value = id;
    clientIdError = "";
    openTab("howto");
  };
  return el(
    "div",
    { class: "row client-row" },
    el("span", { class: "hint" }, "Your Spotify app"),
    el("code", { class: "uri small" }, id),
    change,
  );
}

const MARKS: Record<ServiceId, string> = { spotify: brand.spotify, youtube_music: "Y", apple_music: "A" };

/** One service: its connection, whether it's the one in use, and where its songs go. */
function serviceCard(service: ServiceInfo) {
  const active = snap.settings.active_service === service.id;
  const isSpotify = service.id === "spotify";

  let status: Node;
  let actions: (Node | null)[] = [];
  if (!service.available) {
    status = el("p", { class: "hint" }, "Not available yet");
    actions = [el("span", { class: "soon" }, "Coming soon")];
  } else if (service.signed_in) {
    status = el("p", { class: "hint status-ok" }, `Connected as ${service.account?.name ?? "…"}`);
    const choice = snap.services.filter((x) => x.available).length > 1;
    actions = [
      active && !choice
        ? null
        : active
        ? el("span", { class: "badge" }, "In use")
        : button("Use this", async () => {
            snap.settings = await api.update({ active_service: service.id });
            render();
          }),
      button("Disconnect", async () => {
        await api.signOut();
        await refresh();
      }),
    ];
  } else if (isSpotify && !snap.settings.spotify_client_id) {
    status = el("p", { class: "hint" }, "Not set up yet");
    actions = [button("Set up", () => openTab("howto"), "primary")];
  } else if (isSpotify && signingIn) {
    status = el("p", { class: "hint" }, "Finish signing in in your browser…");
    actions = [button("Cancel", () => api.cancelSignIn())];
  } else {
    status = el("p", { class: "hint" }, "Not connected");
    actions = [button("Connect", signIn, "primary")];
  }

  const header = el(
    "div",
    { class: "row" },
    el("div", { class: "service-mark", ariaHidden: "true", innerHTML: MARKS[service.id] }),
    el("div", { class: "row-text" }, el("div", { class: "row-title" }, service.name), status),
    el("div", { class: "inline" }, ...actions.filter((a): a is Node => a !== null)),
  );
  const connected = service.available && service.signed_in;
  const needsSetup = isSpotify && !snap.settings.spotify_client_id;
  return group(
    header,
    connected && active && isSpotify ? errorLine(snap.now) : null,
    connected
      ? row(
          "Save songs to",
          "Songs already in the list aren't added twice.",
          el("div", { class: "inline" }, targetSelect(service), refreshButton()),
        )
      : null,
    isSpotify && !needsSetup ? clientIdRow() : null,
  );
}

/** Services that aren't ready yet stay hidden until they are. */
function servicesSection() {
  const ready = snap.services.filter((x) => x.available);
  const out: (Node | null)[] = [el("h2", {}, ready.length > 1 ? "Music services" : "Music service")];
  if (ready.length > 1) out.push(el("p", { class: "note top" }, "Tini works with one service at a time: the one marked “In use”."));
  for (const service of ready) {
    out.push(serviceCard(service));
    if (service.id === "spotify") {
      if (signInError) out.push(el("p", { class: "error" }, signInError));
      if (playlistError && service.signed_in) out.push(el("p", { class: "error" }, playlistError));
      if (!service.signed_in && snap.settings.spotify_client_id) {
        out.push(el("p", { class: "note" }, "Sign in with the Spotify Premium account that owns this app."));
      }
    }
    out.push(el("div", { class: "gap" }));
  }
  return out;
}

let keysPop = false;

/** Kept across renders so its turn isn't cut short by the re-render that follows a reset. */
const resetBtn = el("button", { class: "icon-btn reset", innerHTML: icons.reset });
resetBtn.setAttribute("aria-label", "Reset shortcut");
resetBtn.addEventListener("animationend", () => resetBtn.classList.remove("turning"));
resetBtn.onclick = async () => {
  if (recording) await stopRecording();
  resetBtn.classList.remove("turning");
  void resetBtn.offsetWidth; // restart the animation
  resetBtn.classList.add("turning");
  hotkeyError = "";
  try {
    snap.settings = await api.setHotkey(snap.default_hotkey);
    keysPop = true;
  } catch (err) {
    hotkeyError = String(err);
  }
  await refresh();
};

function howtoTab() {
  if (!clientIdInput.value && snap.settings.spotify_client_id) clientIdInput.value = snap.settings.spotify_client_id;
  return [
    el("h2", {}, "Connect Spotify"),
    el(
      "p",
      { class: "note top" },
      "Spotify lets an app be used by only a few accounts, so Tini connects through a free Spotify app of your own. You set it up once.",
    ),
    group(spotifySetup()),
  ];
}

/** The shortcut section of General. */
function shortcutSection() {
  const rec = el("button", { class: "recorder" + (recording ? " recording" : "") + (keysPop ? " pop" : "") });
  keysPop = false;
  if (recording) rec.append("Press the new shortcut…");
  else rec.append(hotkeyKeys(snap.settings.hotkey, snap.os));
  rec.setAttribute("aria-label", "Change shortcut");
  rec.onclick = startRecording;
  const isDefault = sameHotkey(snap.settings.hotkey, snap.default_hotkey, snap.os);
  resetBtn.disabled = isDefault;
  resetBtn.title = isDefault ? "This is the default shortcut" : `Reset to ${prettyHotkey(snap.default_hotkey, snap.os)}`;
  return [
    el("h2", {}, "Shortcut"),
    group(
      row(
        "Save the song that's playing",
        "Works from any app, even when Tini is hidden.",
        el("div", { class: "inline" }, rec, resetBtn),
      ),
    ),
    hotkeyError ? el("p", { class: "error" }, hotkeyError) : null,
    !snap.hotkey_ok && !recording && !hotkeyError
      ? el("p", { class: "error" }, "This shortcut isn't active. Another app may be using it; pick a different one.")
      : null,
    el(
      "p",
      { class: "note" },
      recording
        ? snap.os === "macos"
          ? "Use ⌃, ⌥, ⌘ or a mix of them with a letter or number. Esc cancels."
          : "Use Ctrl, Alt or both with a letter or number. Esc cancels."
        : "Click the keys to record a new shortcut.",
    ),
  ];
}

const CORNERS: [Corner, string][] = [
  ["top_left", "Top left"],
  ["top_right", "Top right"],
  ["bottom_left", "Bottom left"],
  ["bottom_right", "Bottom right"],
];

/** A small screen with a spot in each corner; the picked one holds the card. */
function cornerPicker(current: Corner) {
  const screen = el("div", { class: "corners", role: "radiogroup" });
  screen.setAttribute("aria-label", "Where the card appears");
  for (const [corner, label] of CORNERS) {
    const b = el("button", { class: `corner ${corner}${corner === current ? " on" : ""}`, title: label });
    b.setAttribute("role", "radio");
    b.setAttribute("aria-checked", String(corner === current));
    b.setAttribute("aria-label", label);
    b.onclick = async () => {
      snap.settings = await api.update({ toast_corner: corner });
      render();
      api.previewToast();
    };
    screen.append(b);
  }
  return screen;
}

function cardTab() {
  const s = snap.settings;
  const seconds = el("input", { type: "range", min: "2", max: "20", step: "1", value: String(s.toast_seconds) });
  seconds.setAttribute("aria-label", "How long the card stays");
  const secondsLabel = el("span", { class: "value" }, `${s.toast_seconds}s`);
  seconds.oninput = () => (secondsLabel.textContent = `${seconds.value}s`);
  seconds.onchange = async () => (snap.settings = await api.update({ toast_seconds: Number(seconds.value) }));

  return [
    el("h2", {}, "Now-playing card"),
    group(
      row(
        "Show the card",
        "The cover, title and artist, when a new song starts by itself.",
        toggle("Show the card", s.show_toast, async (v) => {
          snap.settings = await api.update({ show_toast: v });
          render();
        }),
      ),
      s.show_toast
        ? el(
            "div",
            { class: "row sub" },
            el("div", { class: "row-text" }, el("div", { class: "row-title" }, "Stays for")),
            el("div", { class: "inline" }, seconds, secondsLabel, button("Preview", () => api.previewToast())),
          )
        : null,
      s.show_toast
        ? row("Position", CORNERS.find(([c]) => c === s.toast_corner)?.[1] ?? null, cornerPicker(s.toast_corner), "row sub")
        : null,
    ),
    el("h2", {}, "Mini player"),
    group(
      row(
        "Show the mini player",
        "A slim player that stays on top. Drag it anywhere.",
        toggle("Show the mini player", s.show_mini, async (v) => (snap.settings = await api.update({ show_mini: v }))),
      ),
    ),
  ];
}

function sourceLink() {
  const b = el("button", { class: "source", innerHTML: icons.code });
  b.append("Open source on GitHub");
  b.onclick = () => openUrl(REPO_URL).catch(() => {});
  return b;
}

/** A compact About panel: a title and a line of text, with its button beside. */
function panel(title: string, text: (Node | string)[], button?: HTMLElement) {
  const p = el(
    "div",
    { class: "group panel" },
    el("div", { class: "panel-text" }, el("div", { class: "row-title" }, title), el("p", { class: "hint" }, ...text)),
  );
  if (button) p.append(button);
  return p;
}

/** Updates: what Tini knows about a newer version, and the button for it. */
function updatesPanel() {
  if (snap.store) {
    const store = snap.os === "macos" ? "The App Store" : "The Microsoft Store";
    return panel("Updates", [`${store} keeps Tini up to date.`]);
  }
  let text: (Node | string)[];
  let label = "Check";
  let busy = false;
  let action = () => api.checkForUpdates();
  switch (update.state) {
    case "checking":
      text = ["Checking…"];
      busy = true;
      break;
    case "up_to_date":
      text = [el("span", { class: "ok", innerHTML: icons.check }), "You're up to date."];
      break;
    case "downloading":
      text = [`Downloading ${update.version}…${update.percent == null ? "" : ` ${update.percent}%`}`];
      busy = true;
      break;
    case "ready":
      text = [`Tini ${update.version} is ready.`];
      label = "Restart";
      action = () => api.installUpdate();
      break;
    case "failed":
      text = [el("span", { class: "err" }, update.message)];
      label = "Retry";
      break;
    default:
      text = ["Tini checks once a day."];
  }
  const b = el("button", { class: "button light", innerHTML: icons.refresh });
  b.append(label);
  b.disabled = busy;
  b.onclick = async () => {
    b.disabled = true;
    await action().catch(() => {});
  };
  return panel("Updates", text, b);
}

function aboutTab() {
  const appStore = snap.store && snap.os === "macos";
  const support = el("button", { class: "button primary", innerHTML: icons.heart });
  support.append("Support");
  support.onclick = () => openUrl(SUPPORT_URL).catch(() => {});
  return [
    el(
      "div",
      { class: "about" },
      el(
        "div",
        { class: "hero" },
        el("div", { class: "brand", innerHTML: brand.logo }),
        el("p", { class: "tagline" }, "Hear it. Keep it."),
        el("p", { class: "version" }, version ? `Version ${version}` : ""),
        sourceLink(),
      ),
      el(
        "div",
        { class: "panels" },
        // The App Store doesn't allow links to outside payments.
        appStore
          ? panel("Like Tini?", ["It's free and open source. A rating on the App Store helps a lot."])
          : panel("Like Tini?", ["It's free and open source."], support),
        updatesPanel(),
      ),
    ),
  ];
}

// ---------- rendering ----------

function renderTabs() {
  tabsBar.replaceChildren(
    ...TABS.map(([id, label, icon]) => {
      const b = el("button", { class: "tab", innerHTML: icon });
      b.append(label);
      if (id === "about" && update.state === "ready") b.append(el("span", { class: "dot" }));
      b.setAttribute("role", "tab");
      b.setAttribute("aria-selected", String(id === tab));
      b.onclick = () => openTab(id);
      return b;
    }),
  );
}

function render() {
  if (!snap) return;
  renderTabs();
  const views: Record<Tab, () => (Node | null)[]> = {
    history: historyTab,
    general: generalTab,
    card: cardTab,
    howto: howtoTab,
    about: aboutTab,
  };
  app.replaceChildren(...views[tab]().filter((n): n is Node => n != null));
}

function openTab(id: Tab) {
  if (recording) stopRecording();
  tab = id;
  render();
}

async function refresh() {
  snap = await api.state();
  usePlatform(snap);
  history = await api.history().catch(() => history);
  if (!snap.signed_in) {
    playlists = null;
  }
  render();
}

/** Loads the user's playlists: when Tini starts, after signing in, and
 *  when the refresh button is pressed. */
async function loadPlaylists() {
  if (!snap?.signed_in || loadingPlaylists) return;
  loadingPlaylists = true;
  render();
  try {
    playlists = await api.playlists();
    playlistError = "";
  } catch (e) {
    playlistError = `Couldn't load your playlists: ${e}`;
  } finally {
    loadingPlaylists = false;
    render();
  }
}

async function signIn() {
  if (signingIn) return;
  signingIn = true;
  signInError = "";
  render();
  try {
    await api.signIn();
    await refresh();
    loadPlaylists();
  } catch (e) {
    signInError = String(e);
  } finally {
    signingIn = false;
    render();
  }
}

async function startRecording() {
  if (recording) return;
  recording = true;
  hotkeyError = "";
  await api.suspendHotkey(true);
  render();
}

async function stopRecording() {
  recording = false;
  hotkeyError = "";
  await api.suspendHotkey(false);
  await refresh();
}

window.addEventListener("keydown", async (e) => {
  if (!recording) {
    if (e.key === "Escape") win.close();
    return;
  }
  e.preventDefault();
  if (e.key === "Escape") return stopRecording();
  const pressed = eventToHotkey(e, snap.os);
  if (!pressed) return;
  // The default keys keep the default's spelling, so Reset knows them.
  const hotkey = sameHotkey(pressed, snap.default_hotkey, snap.os) ? snap.default_hotkey : pressed;
  hotkeyError = "";
  recording = false;
  try {
    snap.settings = await api.setHotkey(hotkey);
  } catch (err) {
    hotkeyError = String(err);
    await api.suspendHotkey(false);
  }
  await refresh();
});
window.addEventListener("blur", () => recording && stopRecording());

listen<Settings>("settings-changed", (e) => {
  if (!snap) return;
  snap.settings = e.payload;
  render();
});
listen("auth-changed", async () => {
  await refresh();
  loadPlaylists();
});
listen<Tab>("open-tab", (e) => openTab(e.payload));
listen<UpdateStatus>("update-status", (e) => {
  update = e.payload;
  render();
});
listen<SavedSong[]>("history-changed", (e) => {
  history = e.payload;
  if (tab === "history") render();
});
// "2 h" goes stale while the window sits hidden.
window.addEventListener("focus", () => tab === "history" && render());
listen<NowPlaying>("now-playing", (e) => {
  if (!snap) return;
  // Redraw only when a problem appears or goes away.
  const hadError = !!snap.now.error;
  snap.now = e.payload;
  if (hadError !== !!e.payload.error) render();
});

(async () => {
  autostart = await api.autostartEnabled().catch(() => false);
  version = await getVersion().catch(() => "");
  update = (await api.updateStatus().catch(() => null)) ?? update;
  await refresh();
  loadPlaylists();
  // First run: start where the user has something to do.
  if (!snap.signed_in) openTab("general");
})();
