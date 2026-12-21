import { invoke } from "@tauri-apps/api/core";

// Every window imports this file. Tini has no right-click menu, so hide the
// webview's own (Back, Reload, Inspect…).
document.addEventListener("contextmenu", (e) => e.preventDefault());

export interface Track {
  id: string;
  uri: string;
  title: string;
  artists: string[];
  album: string;
  cover_url: string | null;
  duration_ms: number;
  url: string | null;
  source: string;
}

export interface NowPlaying {
  track: Track | null;
  is_playing: boolean;
  progress_ms: number;
  unsupported: boolean;
  error: string | null;
}

export type SaveTarget =
  | { kind: "tini_playlist" }
  | { kind: "liked" }
  | { kind: "playlist"; id: string; name: string };

export type ServiceId = "spotify" | "youtube_music" | "apple_music";

export interface Settings {
  hotkey: string;
  active_service: ServiceId;
  targets: Partial<Record<ServiceId, SaveTarget>>;
  show_toast: boolean;
  show_mini: boolean;
  toast_seconds: number;
  toast_corner: Corner;
  /** The Client ID of the user's own Spotify app. */
  spotify_client_id: string | null;
  /** Whether Tini Picks shows on the user's Spotify profile. */
  tini_cover_set: string | null;
}

export interface ServiceInfo {
  id: ServiceId;
  name: string;
  available: boolean;
  signed_in: boolean;
  account: { id: string; name: string } | null;
}

export interface Snapshot {
  services: ServiceInfo[];
  /** The active service's connection. */
  signed_in: boolean;
  account: { id: string; name: string } | null;
  settings: Settings;
  now: NowPlaying;
  hotkey_ok: boolean;
  os: string;
  /** A store edition (Microsoft Store or Mac App Store), which the store keeps up to date. */
  store: boolean;
  default_hotkey: string;
}

export interface SavedSong {
  id: string;
  title: string;
  artists: string[];
  cover_url: string | null;
  url: string | null;
  uri: string;
  source: string;
  saved_to: string;
  saved_at: number;
}

export type Tab = "history" | "general" | "card" | "howto" | "about";

export const SPOTIFY_DASHBOARD_URL = "https://developer.spotify.com/dashboard";
export const SPOTIFY_REDIRECT_URI = "http://127.0.0.1:43821/callback";
export const REPO_URL = "https://github.com/hasanyalcinkaya/tini";
export const SUPPORT_URL = "https://github.com/sponsors/hasanyalcinkaya";

export const SERVICE_NAMES: Record<string, string> = {
  spotify: "Spotify",
  youtube_music: "YouTube Music",
  apple_music: "Apple Music",
};

export interface PlaylistInfo {
  id: string;
  name: string;
  image: string | null;
}

export type Corner = "top_left" | "top_right" | "bottom_left" | "bottom_right";

export type SettingsPatch = Partial<Pick<Settings, "active_service" | "show_toast" | "show_mini" | "toast_seconds" | "toast_corner">> & {
  target?: { service: ServiceId; target: SaveTarget };
};

export type UpdateStatus =
  | { state: "idle" | "checking" | "up_to_date" }
  | { state: "downloading"; version: string; percent: number | null }
  | { state: "ready"; version: string }
  | { state: "failed"; message: string };

export const api = {
  state: () => invoke<Snapshot>("get_state"),
  signIn: () => invoke<{ id: string; name: string }>("sign_in"),
  signOut: () => invoke<void>("sign_out"),
  cancelSignIn: () => invoke<void>("cancel_sign_in"),
  setClientId: (id: string) => invoke<Settings>("set_client_id", { id }),
  playlists: () => invoke<PlaylistInfo[]>("list_playlists"),
  update: (patch: SettingsPatch) => invoke<Settings>("update_settings", { patch }),
  setHotkey: (hotkey: string) => invoke<Settings>("set_hotkey", { hotkey }),
  suspendHotkey: (suspended: boolean) => invoke<void>("suspend_hotkey", { suspended }),
  saveNow: () => invoke<void>("save_now"),
  player: (action: "toggle" | "next" | "previous") => invoke<void>("player", { action }),
  previewToast: () => invoke<void>("preview_toast"),
  toastHold: () => invoke<void>("toast_hold"),
  toastRelease: () => invoke<void>("toast_release"),
  toastDismiss: () => invoke<void>("toast_dismiss"),
  openSettings: (tab?: Tab) => invoke<void>("open_settings", { tab: tab ?? null }),
  history: () => invoke<SavedSong[]>("get_history"),
  updateStatus: () => invoke<UpdateStatus>("update_status"),
  checkForUpdates: () => invoke<void>("check_for_updates"),
  installUpdate: () => invoke<void>("install_update"),
  autostartEnabled: () => invoke<boolean>("autostart_enabled"),
  setAutostart: (on: boolean) => invoke<boolean>("set_autostart", { on }),
  clearHistory: () => invoke<void>("clear_history"),
};

/** Opens a song in its service's app if that's installed, else in the browser. */
export function openTrack(t: { uri?: string; url: string | null }) {
  const uri = t.uri || spotifyUriFromUrl(t.url) || "";
  return invoke<void>("open_track", { uri, url: t.url }).catch(() => {});
}

/** https://open.spotify.com/track/ID → spotify:track:ID (for songs saved by older versions). */
function spotifyUriFromUrl(url: string | null): string | null {
  const m = url?.match(/^https:\/\/open\.spotify\.com\/(track|episode)\/([A-Za-z0-9]+)/);
  return m ? `spotify:${m[1]}:${m[2]}` : null;
}

export const artists = (t: { artists: string[] }) => t.artists.join(", ");

/** Marks the page for macOS, whose window has the system's own buttons. */
export function usePlatform(snap: Snapshot) {
  document.documentElement.classList.toggle("mac", snap.os === "macos");
}

/** "now", "5 min", "3 h", "Yesterday", "4 d", or a date. */
export function timeAgo(unixSeconds: number): string {
  const s = Math.max(0, Date.now() / 1000 - unixSeconds);
  if (s < 60) return "now";
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  if (s < 2 * 86400) return "Yesterday";
  if (s < 7 * 86400) return `${Math.floor(s / 86400)} d`;
  return new Date(unixSeconds * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Partial<HTMLElementTagNameMap[K]> & { class?: string } = {},
  ...children: (Node | string | null | undefined)[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  const { class: cls, ...rest } = props;
  if (cls) node.className = cls;
  Object.assign(node, rest);
  for (const c of children) if (c != null) node.append(c);
  return node;
}

/** The keys of a shortcut, named the way the user's OS writes them. */
export function hotkeyParts(accel: string, os: string): string[] {
  const mac = os === "macos";
  const map: Record<string, string> = mac
    ? { CommandOrControl: "⌘", CmdOrCtrl: "⌘", Command: "⌘", Super: "⌘", Control: "⌃", Ctrl: "⌃", Alt: "⌥", Option: "⌥", Shift: "⇧" }
    : { CommandOrControl: "Ctrl", CmdOrCtrl: "Ctrl", Control: "Ctrl", Ctrl: "Ctrl", Command: "Win", Super: "Win", Alt: "Alt", Shift: "Shift" };
  return accel.split("+").map((p) => map[p] ?? p);
}

/** Shows a shortcut the way the user's OS writes it. */
export function prettyHotkey(accel: string, os: string): string {
  const parts = hotkeyParts(accel, os);
  return os === "macos" ? parts.join("") : parts.join(" + ");
}

/** The shortcut as a row of key caps. */
export function hotkeyKeys(accel: string, os: string): HTMLElement {
  return el("span", { class: "keys-row" }, ...hotkeyParts(accel, os).map((k) => el("kbd", {}, k)));
}

/** Turns a key press into a shortcut string, or null if it isn't a usable one. */
/**
 * The shortcut a key press makes: Ctrl, Alt or both (and ⌘ on a Mac) with a
 * letter, number, symbol, arrow, space or F key. A press with Shift, or with
 * the Windows key, is ignored, like a press of modifiers alone.
 */
export function eventToHotkey(e: KeyboardEvent, os: string): string | null {
  const mac = os === "macos";
  if (e.shiftKey || (e.metaKey && !mac) || !(e.ctrlKey || e.altKey || e.metaKey)) return null;
  const code = e.code;
  let key: string | null = null;
  if (/^Key[A-Z]$/.test(code)) key = code.slice(3);
  else if (/^Digit[0-9]$/.test(code)) key = code.slice(5);
  else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) key = code;
  else if (code === "Space") key = "Space";
  else if (code.startsWith("Arrow")) key = code.slice(5);
  else if (["Backquote", "Minus", "Equal", "BracketLeft", "BracketRight", "Backslash", "Semicolon", "Quote", "Comma", "Period", "Slash"].includes(code)) key = code;
  if (!key) return null;
  const mods = [e.ctrlKey ? "Control" : null, e.metaKey ? "Command" : null, e.altKey ? "Alt" : null].filter(Boolean);
  return [...mods, key].join("+");
}

/** Whether two shortcuts are the same keys, whatever order or spelling. */
export function sameHotkey(a: string, b: string, os: string): boolean {
  const norm = (h: string) =>
    h
      .split("+")
      .map((k) => (k === "CommandOrControl" || k === "CmdOrCtrl" ? (os === "macos" ? "Command" : "Control") : k === "Ctrl" ? "Control" : k === "Cmd" || k === "Super" ? "Command" : k))
      .sort()
      .join("+");
  return norm(a) === norm(b);
}
