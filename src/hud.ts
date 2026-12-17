import "./theme.css";
import "./hud.css";
import { listen } from "@tauri-apps/api/event";
import { el } from "./api";
import { icons } from "./icons";

interface HudPayload {
  kind: "added" | "exists" | "error";
  message: string;
}

const root = document.getElementById("root")!;
const ICONS = { added: icons.check, exists: icons.info, error: icons.alert };

listen<HudPayload>("hud", (e) => {
  const { kind, message } = e.payload;
  const pill = el("div", { class: `pill ${kind}`, innerHTML: ICONS[kind] });
  pill.append(el("span", { class: "ellipsis", title: message }, message));
  root.replaceChildren(pill);
});
listen("hud-hide", () => root.firstElementChild?.classList.add("leave"));
