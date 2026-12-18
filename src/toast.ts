import "./theme.css";
import "./card.css";
import "./toast.css";
import { listen } from "@tauri-apps/api/event";
import { api, artists, el, openTrack, prettyHotkey, SERVICE_NAMES, Track } from "./api";
import { icons } from "./icons";

interface ToastPayload {
  track: Track;
  seconds: number;
  hotkey: string;
  from_left: boolean;
}

const root = document.getElementById("root")!;
let os = "windows";
api.state().then((s) => (os = s.os)).catch(() => {});

function render({ track: t, seconds, hotkey, from_left }: ToastPayload) {
  const card = el("div", { class: from_left ? "card enter left" : "card enter" });
  const cover = t.cover_url
    ? el("img", { class: "cover", src: t.cover_url, alt: "" })
    : el("div", { class: "cover placeholder", innerHTML: icons.note });

  const title = el("div", { class: "title ellipsis" + (t.url ? " link" : ""), title: t.title }, t.title);
  if (t.url) title.onclick = () => openTrack(t);
  const service = SERVICE_NAMES[t.source];
  const meta = el(
    "div",
    { class: "meta" },
    el("div", { class: "eyebrow" }, service ? `Now playing · ${service}` : "Now playing"),
    title,
    el("div", { class: "artist ellipsis", title: artists(t) }, artists(t)),
  );

  const save = el("button", { class: "save" }, "Save");
  save.onclick = async () => {
    save.disabled = true;
    await api.saveNow();
  };
  const side = el("div", { class: "side" }, save, el("span", { class: "hint" }, prettyHotkey(hotkey, os)));

  const close = el("button", { class: "icon-btn close", innerHTML: icons.close });
  close.setAttribute("aria-label", "Dismiss");
  close.onclick = () => api.toastDismiss();

  const bar = el("div", { class: "bar countdown" });
  bar.style.animationDuration = `${seconds}s`;

  card.append(cover, meta, side, close, bar);
  card.onmouseenter = () => {
    card.classList.add("held");
    api.toastHold();
  };
  card.onmouseleave = () => {
    card.classList.remove("held");
    api.toastRelease();
  };
  root.replaceChildren(card);
}

listen<ToastPayload>("toast", (e) => render(e.payload));
listen("toast-hide", () => root.firstElementChild?.classList.add("leave"));
