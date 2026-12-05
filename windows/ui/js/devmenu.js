// The menu of a device row, on a right-click in the sidebar and in the panel: what is done most with that device, without opening
// its page. Every item does what the same button on the page of the device does, and is grey or gone for the same reasons.
import { html, render, useEffect, useLayoutEffect, useRef, useState } from "../vendor/preact-htm.js";
import { call } from "./backend.js";
import { canRing, isRinging, playSound } from "./find.js";
import { Icon } from "./icons.js";
import { t } from "./i18n.js";
import { say, set, state, useStore } from "./store.js";

const failed = (e) => say(String(e && e.message ? e.message : e));
const isComputer = (d) => d.platform === "macos" || d.platform === "windows" || d.platform === "linux";
const hasCap = (d, cap) => Array.isArray(d.caps) && d.caps.includes(cap);

/** The devices the pointer can go over to: the same test as `eligible` in arrange.rs. A phone takes it only when it says so. */
const mouseFits = (d) => isComputer(d) || (d.platform === "android" && hasCap(d, "pointer.in"));

/** On for a device when the shared mouse is on and that device has a place next to this screen, as on the Mac. */
const mouseOn = (d) => state.settings.pointerShare !== false && (state.settings.layout || []).some((s) => s.device === d.id);

/**
 * On: the device keeps the place it had, or goes to the right, where an unarranged device counts as standing. Off takes it out of
 * the arrangement and leaves the shared mouse on for the others, as the Mac does. The arrangement sends no settings of its own, so
 * they are read again for the checkmark of the next menu.
 */
async function toggleMouse(d) {
  if (!state.canShare) return say(t("share_pointer_linux"));
  try {
    if (mouseOn(d)) {
      await call("arrange_remove", { id: d.id });
    } else {
      if (!(state.settings.layout || []).some((s) => s.device === d.id)) await call("arrange_side", { id: d.id, edge: "right" });
      if (state.settings.pointerShare === false) await call("set_settings", { patch: { pointerShare: true } });
    }
    const now = await call("get_state");
    if (now && now.settings) set({ settings: now.settings });
  } catch (e) { failed(e); }
}

async function sendClipboard(d) {
  try { await call("send_clipboard", { ids: [d.id] }); say(t("clipboard_sent")); }
  catch (e) { failed(e === "no-text" ? t("no_text") : e); }
}

/**
 * The items for one device, in the order of every platform. An item is { icon, label, run, disabled, grey, check, danger } or "line".
 * Disabled is what the page disables (nothing to be done until the device is back); grey still runs, and the run says why.
 */
function itemsFor(d, actions) {
  const computer = isComputer(d);
  const phone = d.platform === "android";
  const extendOn = state.hosting.some((h) => h.peer === d.id && h.extend);
  const items = [
    { icon: "send", label: t("menu_send_files"), disabled: !!d.quiet, run: () => actions.sendFiles(d) },
    { icon: "clipboard", label: t("send_clipboard"), disabled: !d.online, run: () => sendClipboard(d) },
  ];
  // A phone rings while it is inactive, as on its page, so the connection decides and not whether it is active.
  if (phone) {
    items.push({ icon: "bell-ringing", label: t("play_sound"), disabled: !d.online && !d.linked,
      run: () => call("ring", { id: d.id, on: true }).then(() => say(t("plays_sound", d.name))).catch(failed) });
  } else if (computer) {
    const on = isRinging(d.id);
    items.push({ icon: on ? "bell-off" : "bell-ringing", label: on ? t("stop_sound") : t("play_sound"), grey: !on && !canRing(d), run: () => playSound(d) });
  }
  if (mouseFits(d)) {
    const on = mouseOn(d);
    items.push({ icon: "pointer", label: t("menu_mouse"), check: on, grey: !state.canShare, disabled: state.canShare && !d.online && !on, run: () => toggleMouse(d) });
  }
  if (computer || phone) {
    items.push({ icon: extendOn ? "circle-x" : "device-desktop", label: extendOn ? t("extend_stop") : t("extend_to"),
      disabled: !d.online && !extendOn, grey: !extendOn && (!hasCap(d, "screen.extend.view") || !state.canExtend),
      run: () => (extendOn ? call("display_offer_stop", { id: d.id }).catch(failed)
        : !hasCap(d, "screen.extend.view") ? say(t("extend_update"))
        : !state.canExtend ? say(t("extend_cant_here"))
        : call("display_offer", { id: d.id }).then(() => say(t("extend_asked", d.name))).catch(failed)) });
    // The other device's screen here: a phone's to look at, a computer's to control, the same window either way.
    const show = () => call("live_start", { id: d.id, kind: "screen", name: d.name, computer, mac: d.platform === "macos" }).catch(failed);
    if (phone) {
      items.push({ icon: "device-mobile", label: t("live_show_screen"), disabled: !d.online, grey: !hasCap(d, "screen.host"),
        run: () => (hasCap(d, "screen.host") ? show() : say(t("live_update_phone"))) });
    } else {
      items.push({ icon: "device-desktop", label: t("host_view"), disabled: !d.online, grey: !hasCap(d, "screen.host"),
        run: () => (hasCap(d, "screen.host") ? show() : say(t("host_off", d.name))) });
    }
  }
  items.push("line");
  // Never greyed: it is how an inactive device comes back.
  items.push({ icon: "power", label: t("inactive_title"), check: !d.inactive, run: () => call("set_inactive", { id: d.id, inactive: !d.inactive }).catch(failed) });
  items.push({ icon: "settings", label: t("menu_settings"), run: () => actions.settings(d) });
  items.push("line");
  items.push({ icon: "trash", label: t("menu_remove"), danger: true, run: () => actions.remove(d) });
  return items;
}

const PAD = 8;

function DeviceMenu({ id, actions, x, y, close }) {
  useStore();
  const box = useRef(null);
  // Whether the item in focus was put there by the pointer. The first arrow key then moves on from it; otherwise it lights the first item.
  const byMouse = useRef(false);
  const [at, setAt] = useState(null);
  const device = state.devices.find((d) => d.id === id);

  // Measured before it is shown: below and right of the pointer where it fits, else turned to fit inside the window.
  useLayoutEffect(() => {
    if (!box.current) return;
    // Its own size and not its box on screen: the opening animation starts it smaller.
    const width = box.current.offsetWidth, height = box.current.offsetHeight;
    const left = x + width + PAD <= innerWidth ? x : Math.max(PAD, x - width);
    const up = y + height + PAD > innerHeight && y - height >= PAD;
    const top = up ? y - height : Math.max(PAD, Math.min(y, innerHeight - height - PAD));
    setAt({ left, top, origin: (up ? "bottom " : "top ") + (left < x ? "right" : "left") });
    const first = box.current.querySelector(".menuitem:not(:disabled)");
    if (first) first.focus({ preventScroll: true });
  }, []);

  useEffect(() => {
    const items = () => [...box.current.querySelectorAll(".menuitem:not(:disabled)")];
    const move = (step) => {
      const list = items();
      const now = list.indexOf(document.activeElement);
      const lit = box.current.classList.contains("kbd") || byMouse.current;
      box.current.classList.add("kbd");
      byMouse.current = false;
      if (!list.length || (!lit && now >= 0)) return;
      const next = now < 0 ? (step > 0 ? 0 : list.length - 1) : (now + step + list.length) % list.length;
      list[next].focus({ preventScroll: true });
    };
    const key = (e) => {
      if (e.key === "Escape" || e.key === "Tab") { e.preventDefault(); e.stopPropagation(); close(); }
      else if (e.key === "ArrowDown") { e.preventDefault(); move(1); }
      else if (e.key === "ArrowUp") { e.preventDefault(); move(-1); }
      else if (e.key === "Home") { e.preventDefault(); box.current.classList.add("kbd"); items()[0]?.focus({ preventScroll: true }); }
      else if (e.key === "End") { e.preventDefault(); box.current.classList.add("kbd"); items().at(-1)?.focus({ preventScroll: true }); }
    };
    // Anything that would leave it standing in the wrong place closes it: a press elsewhere, scrolling, a smaller window, another app.
    const away = (e) => { if (!box.current.contains(e.target)) close(); };
    document.addEventListener("keydown", key, true);
    document.addEventListener("mousedown", away, true);
    document.addEventListener("scroll", away, true);
    window.addEventListener("resize", close);
    window.addEventListener("blur", close);
    return () => {
      document.removeEventListener("keydown", key, true);
      document.removeEventListener("mousedown", away, true);
      document.removeEventListener("scroll", away, true);
      window.removeEventListener("resize", close);
      window.removeEventListener("blur", close);
    };
  }, []);

  useEffect(() => { if (!device) close(); }, [device]);
  if (!device) return null;

  // No line at the start or the end, and never two in a row, whatever was left out above it.
  const shown = itemsFor(device, actions).filter((it, i, all) => it !== "line" || (i > 0 && i < all.length - 1 && all[i - 1] !== "line"));
  const pick = (it) => { close(); it.run(); };
  return html`<div ref=${box} class="ctxmenu" role="menu" aria-label=${device.name}
    style=${at ? { left: at.left + "px", top: at.top + "px", transformOrigin: at.origin } : { left: x + "px", top: y + "px", visibility: "hidden" }}
    onContextMenu=${(e) => e.preventDefault()} onMouseMove=${() => box.current.classList.remove("kbd")}>
    ${shown.map((it, i) => it === "line"
      ? html`<div class="ctxline" role="separator" key=${"line" + i}></div>`
      : html`<button key=${it.label} role=${it.check === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked=${it.check === undefined ? undefined : String(!!it.check)}
          class=${"menuitem" + (it.danger ? " danger" : "") + (it.grey ? " grey" : "")} disabled=${!!it.disabled}
          onMouseEnter=${(e) => { byMouse.current = true; e.currentTarget.focus({ preventScroll: true }); }} onClick=${() => pick(it)}>
          <${Icon} name=${it.icon} size=${16} /><span class="grow">${it.label}</span>
          <span class="ctxcheck">${it.check && html`<${Icon} name="check" size=${15} />`}</span>
        </button>`)}
  </div>`;
}

let closeOpen = null;

/**
 * Opens the menu of a device at the pointer, from a `contextmenu` event. [actions] holds what differs between the main window and the
 * panel: sendFiles, settings and remove, each called with the device.
 */
export function openDeviceMenu(event, device, actions) {
  event.preventDefault();
  event.stopPropagation();
  showDeviceMenu(device.id, actions, event.clientX, event.clientY);
}

/** Opens the menu of a device at a place in the window. Separate from the event for a look in the browser, where nothing right-clicks. */
export function showDeviceMenu(id, actions, x, y) {
  if (closeOpen) closeOpen();
  const host = document.createElement("div");
  document.body.appendChild(host);
  let open = true;
  const close = () => {
    if (!open) return;
    open = false;
    if (closeOpen === close) closeOpen = null;
    // Out of the event that closed it: preact must not take away the tree of a handler that is still running.
    setTimeout(() => { render(null, host); host.remove(); }, 0);
    if (state.menuFor === id) set({ menuFor: null });
  };
  closeOpen = close;
  set({ menuFor: id });
  render(html`<${DeviceMenu} id=${id} actions=${actions} x=${x} y=${y} close=${close} />`, host);
}

/**
 * The question before a device is removed, for a window without the dialogs of the main one (the panel): the same words and buttons.
 * Drawn over the page itself, as the question about free space is.
 */
export function confirmRemove(device) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const finish = () => {
    window.removeEventListener("keydown", onKey, true);
    render(null, host);
    host.remove();
  };
  const onKey = (e) => { if (e.key === "Escape") { e.stopPropagation(); finish(); } };
  window.addEventListener("keydown", onKey, true);
  const remove = async () => { finish(); try { await call("remove_device", { id: device.id }); } catch (e) { say(String(e)); } };
  render(html`<div class="scrim" onClick=${(e) => e.target === e.currentTarget && finish()}>
    <div class="dialog" role="alertdialog"><h2>${t("remove_device")}</h2><p>${t("remove_confirm", device.name)}</p>
      <div style="display:flex;gap:8px;justify-content:flex-end">
        <button class="btn" onClick=${finish}>${t("cancel")}</button>
        <button class="btn accent" onClick=${remove}>${t("remove")}</button>
      </div></div></div>`, host);
}
