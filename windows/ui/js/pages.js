// The pages of the main window.
import { html, useEffect, useRef, useState } from "../vendor/preact-htm.js";
import { call, listen, native } from "./backend.js";
import { ArrangementEditor } from "./arrange.js";
import { BatteryRing, Chip, DeviceArt, DeviceGlyph, PlayersCard, RowMenu, Switch, ago, deviceChips, fmtSize, platformIcon, watchPhoneId } from "./components.js";
import { Icon } from "./icons.js";
import { FindSoundRow, LastSeen, PlaySoundButton } from "./find.js";
import { MicButton, OutputButton } from "./output.js";
import { ActivityDetail, HealthOverview, HeartDetail, SleepDetail, WatchGlance } from "./health.js";
import { language, setLanguage, t } from "./i18n.js";
import { say, set, state } from "./store.js";
import { filesFolder } from "./drops.js";
import { sendChecked } from "./space.js";
import { CircleSettings } from "./circle.js";

const failed = (e) => say(String(e && e.message ? e.message : e));
/** Where the camera of a phone goes for OBS: the port of `tsout` in the core. */
const OBS_ADDRESS = "udp://127.0.0.1:47993";

/** What came of a send, as a short message. */
export function afterSend(result) {
  if (result.folders) say(t("folders_skipped"));
  else if (result.sent) say(t("files_offered"));
  if (result.queued) say(t("queued_n", result.queued));
  if (result.offline) say(t("offline_n", result.offline));
}

export async function sendPaths(ids, paths) {
  if (!ids.length || !paths.length) return;
  try { const result = await sendChecked("send_paths", { ids, paths }); if (result) afterSend(result); } catch (e) { failed(e); }
}

// ---- Pairing ------------------------------------------------------------------------

export function PairPanel({ onDone }) {
  const [tab, setTab] = useState("show");
  const [offer, setOffer] = useState(null);
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [copied, setCopied] = useState(false);

  const fresh = async () => {
    try { setOffer(await call("create_pairing")); } catch (e) { setProblem(String(e)); }
  };
  useEffect(() => { fresh(); return () => { call("cancel_pairing"); }; }, []);

  const pair = async () => {
    setBusy(true);
    setProblem("");
    try {
      const id = await call("pair", { uri: link });
      set({ selected: id, page: "device" });
      onDone && onDone();
    } catch (e) {
      setProblem(t("pair_failed") + ": " + String(e));
    }
    setBusy(false);
  };
  const copy = async () => {
    try { await navigator.clipboard.writeText(offer.uri); setCopied(true); setTimeout(() => setCopied(false), 1500); } catch (e) { failed(e); }
  };

  return html`<div>
    <div class="seg">
      <button class=${tab === "show" ? "on" : ""} onClick=${() => setTab("show")}>${t("show_code")}</button>
      <button class=${tab === "enter" ? "on" : ""} onClick=${() => setTab("enter")}>${t("enter_code")}</button>
    </div>
    ${tab === "show" && html`
      <div class="qr" dangerouslySetInnerHTML=${{ __html: offer ? offer.qr : "" }}></div>
      ${offer && offer.code && html`<div class="typecode"><div class="muted small">${t("or_type_code")}</div><div class="digits">${offer.code}</div></div>`}
      <div style="display:flex;gap:8px">
        <input type="text" class="grow" readonly value=${offer ? offer.uri : ""} onFocus=${(e) => e.target.select()} />
        <button class="btn" onClick=${copy}><${Icon} name=${copied ? "check" : "copy"} size=${16} />${copied ? t("copied") : t("copy_link")}</button>
      </div>
      <div style="margin-top:10px"><button class="btn small" onClick=${fresh}><${Icon} name="refresh" size=${14} />${t("new_code")}</button></div>`}
    ${tab === "enter" && html`
      <label class="muted small" for="link">${t("paste_label")}</label>
      <div style="display:flex;gap:8px;margin-top:6px">
        <input id="link" type="text" class="grow" placeholder=${t("code_placeholder")} value=${link} onInput=${(e) => setLink(e.target.value)} />
        <button class="btn accent" disabled=${busy || !link.trim()} onClick=${pair}>${busy ? t("pairing") : t("pair")}</button>
      </div>`}
    ${problem && html`<p style="color:var(--bad)">${problem}</p>`}
    <p class="muted small" style="margin-bottom:0">${t("firewall")}</p>
  </div>`;
}

export function Welcome() {
  return html`<div class="wrap">
    <div>
      <h1>${t("welcome_title")}</h1>
      <p class="lead">${t("welcome_lead")}</p>
    </div>
    <div class="card" style="display:grid;grid-template-columns:1fr 1fr;gap:24px;align-items:start">
      <ol style="margin:0;padding-left:20px;display:flex;flex-direction:column;gap:10px">
        <li>${t("step1")}</li><li>${t("step2")}</li><li>${t("step3")}</li>
      </ol>
      <${PairPanel} />
    </div>
  </div>`;
}

// ---- A device -----------------------------------------------------------------------

function Offers({ device }) {
  return state.offers.filter((o) => o.from === device.id).map((o) => html`<div class="banner" key=${o.offer}>
    <${Icon} name="download" size=${20} />
    <div class="grow">
      <div style="font-weight:600">${t("wants_to_send", o.fromName, o.items.length)}</div>
      <div class="small muted ellipsis">${o.items.map((i) => i.name + " (" + fmtSize(i.size) + ")").join(", ")}</div>
    </div>
    <button class="btn accent small" onClick=${() => call("accept_offer", { from: o.from, offer: o.offer }).catch(failed)}>${t("accept")}</button>
    <button class="btn small" onClick=${() => call("decline_offer", { from: o.from, offer: o.offer }).catch(failed)}>${t("decline")}</button>
  </div>`);
}

// How each kind of file looks in a row, as [colour, icon]. The kinds are those the page Shared filters by (kindOf).
const KIND_LOOK = { pictures: ["picture", "photo"], videos: ["video", "video"], audio: ["sound", "music"], documents: ["paper", "file"] };
const fileKind = (name) => KIND_LOOK[kindOf(name || "")] || ["other", "file"];

/** Why a file did not get there, in words. The core gives a fixed code (R-V13, docs/TRANSFERS.md); anything else is an older version
    talking, whose words are not shown as they are. */
function reasonText(error, incoming, name) {
  const dir = incoming ? "in" : "out";
  const who = name || t("halfway_other_device");
  switch (error) {
    case "cancelled": case "declined": case "expired": return t(error);
    case "gone": case "changed": return t(`reason_${error}_${dir}`, who);
    case "no space": return t(`reason_no_space_${dir}`, who);
    case "connection lost": return t("reason_connection_lost", who);
    case "checksum failed": return t("reason_checksum");
    case "not saved": return t(`reason_not_saved_${dir}`, who);
    case "inactive": return t("reason_inactive", who);
    default: return t("failed");
  }
}
const failedText = (item, peer) => reasonText(item.error, item.incoming, peer && peer.name);

/** One transfer with one device, laid out like a transfer that stopped halfway. An outgoing offer to several devices has a row per
    device, so each can be stopped on its own. */
function UnderwayRow({ row }) {
  const device = state.devices.find((d) => d.id === row.peer);
  const name = device ? device.name : t("halfway_other_device");
  const title = row.more ? t("halfway_more", row.name, row.more) : row.name;
  const pct = row.total ? Math.min(100, Math.round((row.done / row.total) * 100)) : 0;
  const waitingIn = row.kind === "waiting" && row.incoming;
  const sub = {
    queued: () => t("underway_queued", name),
    waiting: () => (row.incoming ? t("underway_waiting_in", name, fmtSize(row.total)) : t("underway_waiting_out", name)),
    running: () => t(row.incoming ? "underway_running_in" : "underway_running_out", fmtSize(row.done), fmtSize(row.total), name),
    failed: () => reasonText(row.error, false, name),
  }[row.kind]();
  const icon = { queued: "hourglass", waiting: row.incoming ? "download" : "hourglass", running: row.incoming ? "arrow-down" : "arrow-up", failed: "alert-triangle" }[row.kind];
  const again = () => call("underway_send_again", { peer: row.peer, offer: row.offer }).then((result) => (result.gone ? say(t("reason_gone_out")) : afterSend(result))).catch(failed);
  const hide = () => call("underway_hide", { id: row.id }).catch(failed);
  const stop = () => call("underway_stop", { peer: row.peer, offer: row.offer, incoming: row.incoming }).catch(failed);
  return html`<div class=${"item underway " + row.kind}>
    <span class=${"kind " + (row.kind === "failed" ? "k-bad" : "k-picture")}><${Icon} name=${icon} size=${17} /></span>
    <div class="grow">
      <div style="font-weight:500;overflow-wrap:anywhere">${title}</div>
      <div class="small muted">${sub}</div>
      ${row.kind === "running" && html`<div class="prog"><i style=${`width:${pct}%`}></i></div>`}
    </div>
    <div class="halfway-buttons">
      ${waitingIn && html`<button class="btn small" onClick=${() => call("decline_offer", { from: row.peer, offer: row.offer }).catch(failed)}>${t("decline")}</button>
        <button class="btn accent small" onClick=${() => call("accept_offer", { from: row.peer, offer: row.offer }).catch(failed)}>${t("accept")}</button>`}
      ${row.kind === "failed" && html`<button class="btn small" onClick=${again}>${t("underway_send_again")}</button>
        <button class="ib" title=${t("underway_hide")} aria-label=${t("underway_hide")} onClick=${hide}><${Icon} name="x" size=${17} /></button>`}
      ${(row.kind === "queued" || row.kind === "running" || (row.kind === "waiting" && !row.incoming)) && html`<button class="ib" title=${t(row.kind === "queued" ? "underway_do_not_send" : "underway_stop")} aria-label=${t(row.kind === "queued" ? "underway_do_not_send" : "underway_stop")} onClick=${stop}><${Icon} name="x" size=${17} /></button>`}
    </div>
  </div>`;
}

/** On top of the page Shared: Underway is what this computer sends, Incoming what comes in, including what stopped halfway (P2). */
function UnderwaySection() {
  const out = state.underway.filter((x) => !x.incoming);
  const inn = state.underway.filter((x) => x.incoming);
  return html`${out.length > 0 && html`<div class="underway-group"><h2>${t("underway_title")}</h2>
      <div class="card flush">${out.map((x) => html`<${UnderwayRow} row=${x} key=${x.id} />`)}</div></div>`}
    ${(inn.length > 0 || state.halfway.length > 0) && html`<div class="underway-group"><h2>${t("incoming_title")}</h2>
      <div class="card flush">${state.halfway.map((x) => html`<${HalfwayRow} item=${x} key=${x.from + "-" + x.offer} />`)}
        ${inn.map((x) => html`<${UnderwayRow} row=${x} key=${x.id} />`)}</div></div>`}`;
}

/** A transfer that stopped halfway before this start: nothing goes on until the person says so. */
function HalfwayRow({ item }) {
  const device = state.devices.find((d) => d.id === item.from);
  const online = Boolean(device && device.online);
  const name = device ? device.name : t("halfway_other_device");
  const title = item.more ? t("halfway_more", item.name, item.more) : item.name;
  const pct = item.total ? Math.min(100, Math.round((item.done / item.total) * 100)) : 0;
  const goOn = () => (online ? call("halfway_go_on", { from: item.from, offer: item.offer }).catch(failed) : say(t("halfway_away_toast", name)));
  return html`<div class=${"item halfway" + (online ? "" : " away")}>
    <span class="kind k-picture"><${Icon} name="player-pause" size=${17} /></span>
    <div class="grow">
      <div style="font-weight:500;overflow-wrap:anywhere">${title}</div>
      <div class="small muted">${online ? t("halfway_row", fmtSize(item.done), fmtSize(item.total), name) : t("halfway_row_away", name)}</div>
      <div class="prog"><i style=${`width:${pct}%`}></i></div>
    </div>
    <div class="halfway-buttons">
      <button class="btn small" onClick=${() => call("halfway_throw_away", { from: item.from, offer: item.offer }).catch(failed)}>${t("halfway_throw_away")}</button>
      <button class=${"btn accent small" + (online ? "" : " dim")} onClick=${goOn}>${t("halfway_go_on")}</button>
    </div>
  </div>`;
}

/** A file that went or came. On the page Shared it is a line of a table ([columns]): size, when and how it stands each in a
    column of their own. Everything that can be done with it is under its three dots. */
export function TransferRow({ item, chosen, selected, columns, onClick, onDblClick }) {
  const peer = state.devices.find((d) => d.id === item.peer);
  const active = item.state === "active";
  const bad = item.state === "failed";
  const pct = item.total ? Math.min(100, Math.round((item.done / item.total) * 100)) : 0;
  const reason = bad ? failedText(item, peer) : null;
  const detail = active ? fmtSize(item.done) + " / " + fmtSize(item.total) + (item.speed ? " · " + fmtSize(item.speed) + "/s" : "") : bad ? null : fmtSize(item.total);
  const when = !active && item.updatedAt ? ago(item.updatedAt) : null;
  const [kind, icon] = fileKind(item.name);
  const there = item.state === "done" && item.incoming && item.location;
  const tile = chosen ? html`<span class="kind chosen"><${Icon} name="check" size=${17} /></span>` : html`<span class=${"kind k-" + kind}><${Icon} name=${icon} size=${17} /></span>`;
  const arrow = html`<${Icon} name=${item.incoming ? "arrow-down" : "arrow-up"} size=${12} class="dir" />`;
  const menu = html`<${RowMenu} label=${t("more")} items=${[
    active && { icon: "x", label: t("cancel_transfer"), danger: true, run: () => call("transfer_cancel", { id: item.id, peer: item.peer, incoming: Boolean(item.incoming) }).catch(failed) },
    there && { icon: "external-link", label: t("open"), run: () => call("open_path", { path: item.location }).catch(failed) },
    there && { icon: "folder-open", label: t("show_in_folder"), run: () => call("reveal_path", { path: item.location }).catch(failed) },
    !active && { icon: "x", label: t("remove_from_list"), run: () => call("transfers_remove", { ids: [item.id] }).then(() => set({ transfers: state.transfers.filter((x) => x.id !== item.id) })).catch(failed) },
  ]} />`;
  const cls = "item transfer" + (chosen ? " chosen" : "") + (selected ? " selected" : "") + (onClick ? " pickable" : "");
  if (columns) return html`<div class=${cls + " cols"} onMouseDown=${noTextPick} onClick=${onClick} onDblClick=${onDblClick}>
    ${tile}
    <div class="grow">
      <div class="ellipsis" style="font-weight:500">${item.name}</div>
      <div class="small muted ellipsis">${arrow}${t(item.incoming ? "from_device" : "to_device", peer ? peer.name : "?")}</div>
      ${active && html`<div class="prog"><i style=${`width:${pct}%`}></i></div>`}
    </div>
    <span class="col size small muted">${item.total ? fmtSize(item.total) : ""}</span>
    <span class="col when small muted">${when || ""}</span>
    <span class="col state">${reason ? html`<span class="reason">${reason}</span>` : html`<span class="small muted">${active ? pct + "%" : t(item.incoming ? "dir_received" : "dir_sent")}</span>`}</span>
    ${menu}
  </div>`;
  return html`<div class=${cls} onMouseDown=${noTextPick} onClick=${onClick}>
    ${tile}
    <div class="grow">
      <div class="ellipsis" style="font-weight:500">${item.name}</div>
      <div class="small muted ellipsis">${arrow}${[peer && peer.name, detail, when].filter(Boolean).join(" · ")}</div>
      ${active && html`<div class="prog"><i style=${`width:${pct}%`}></i></div>`}
    </div>
    ${reason && html`<span class="reason">${reason}</span>`}
    ${menu}
  </div>`;
}

/** The file that is picked on the page Shared, beside the list when the window is wide enough for both. */
function SharedDetail({ item }) {
  const peer = state.devices.find((d) => d.id === item.peer);
  const [kind, icon] = fileKind(item.name);
  const bad = item.state === "failed";
  const reason = bad ? failedText(item, peer) : null;
  const there = item.state === "done" && item.incoming && item.location;
  const folder = item.location ? item.location.replace(/[\\/][^\\/]*$/, "") : null;
  return html`<aside class="card detail" key=${item.id}>
    <div class=${"preview kind k-" + kind}><${Icon} name=${icon} size=${34} /></div>
    <div class="dname">${item.name}</div>
    <dl class="facts">
      <dt>${t(item.incoming ? "fact_from" : "fact_to")}</dt><dd>${peer ? peer.name : "?"}</dd>
      ${item.total > 0 && html`<dt>${t("col_size")}</dt><dd>${fmtSize(item.total)}</dd>`}
      ${item.updatedAt && html`<dt>${t("col_when")}</dt><dd>${ago(item.updatedAt)}</dd>`}
      ${reason && html`<dt>${t("col_state")}</dt><dd class="bad">${reason}</dd>`}
      ${folder && html`<dt>${t("fact_folder")}</dt><dd class="path">${folder}</dd>`}
    </dl>
    <div class="grow"></div>
    ${there && html`<button class="btn accent" onClick=${() => call("open_path", { path: item.location }).catch(failed)}>${t("open")}</button>
      <button class="btn" onClick=${() => call("reveal_path", { path: item.location }).catch(failed)}><${Icon} name="folder-open" size=${17} />${t("show_in_folder")}</button>`}
  </aside>`;
}

const wideWindow = window.matchMedia("(min-width: 1320px)");
/** True while the window has room for the picked file beside the list. */
function useWide() {
  const [wide, setWide] = useState(wideWindow.matches);
  useEffect(() => {
    const look = () => setWide(wideWindow.matches);
    wideWindow.addEventListener("change", look);
    return () => wideWindow.removeEventListener("change", look);
  }, []);
  return wide;
}

/** [disabled] greys the row out, and [why] says in its place what has to be done before it works. */
function SettingRow({ icon, title, sub, on, onChange, children, disabled, why, grey }) {
  return html`<div class=${"setting" + (disabled || grey ? " disabled" : "")}>
    <${Icon} name=${icon} size=${20} />
    <div class="grow"><div class="t">${title}</div>${(why || sub) && html`<div class="s">${why || sub}</div>`}</div>
    ${children || html`<${Switch} on=${on && !disabled} onChange=${onChange} label=${title} disabled=${disabled} grey=${grey} />`}
  </div>`;
}

/** On which side of this computer a device stands: left or right, as the desk seen from the front. It is the same as putting the box of
 *  the device left or right of this screen in the arrangement, and "Find by sound" fills it in for a device that can listen. */
function SideRow({ device }) {
  const [view, setView] = useState(null);
  const [finding, setFinding] = useState(false);
  useEffect(() => {
    let off;
    const load = () => call("arrange_state").then(setView).catch(() => {});
    load();
    listen("arrangement", setView).then((f) => { off = f; });
    return () => { if (off) off(); };
  }, [device.id]);
  const mine = view && view.devices.find((d) => d.id === device.id);
  const edge = mine && mine.placed ? mine.placed.edge : null;
  // Nothing chosen yet counts as right, as a second screen and the shared mouse take it. Above or below is neither.
  const side = edge === null ? "right" : edge;
  const pick = (name) => call("arrange_side", { id: device.id, edge: name }).then(setView).catch(failed);
  const find = () => {
    setFinding(true);
    call("side_find", { id: device.id, audible: false })
      .then((found) => {
        if (found.startsWith("quiet-")) { say(t("side_quiet_missed", device.name)); return; }
        say(t(found === "left" ? "side_left" : found === "right" ? "side_right" : found === "unsure" ? "side_unsure" : found === "not-listening" ? "side_not_listening" : "side_not_heard", device.name));
      })
      .catch(failed)
      .finally(() => setFinding(false));
  };
  const option = (name) => {
    const on = side === name;
    const glyph = html`<${Icon} name=${platformIcon(device.platform)} size=${16} />`;
    const word = html`<span>${t(name === "left" ? "side_left_word" : "side_right_word")}</span>`;
    return html`<button type="button" class=${on ? "on" : ""} aria-pressed=${on} title=${t(name === "left" ? "side_put_left" : "side_put_right")}
      onClick=${() => { if (!on || edge === null) pick(name); }}>${name === "left" ? html`${glyph}${word}` : html`${word}${glyph}`}</button>`;
  };
  return html`<${SettingRow} icon="devices" title=${t("side_where", device.name)} sub=${t("side_where_sub")}>
    <div class="side-row-end">
      ${hasListen(device) && html`<button class="btn small" disabled=${!device.online || finding} onClick=${find}>${finding ? t("side_listening") : t("side_find")}</button>`}
      <div class="side-pick" role="group" aria-label=${t("side_where", device.name)}>
        ${option("left")}
        <${Icon} name=${state.hasLid ? "device-laptop" : "device-desktop"} size=${17} />
        ${option("right")}
      </div>
    </div>
  <//>`;
}
const hasListen = (device) => Array.isArray(device.caps) && device.caps.includes("side.listen");

/** Why this system will not let Tandem drive the pointer and keyboard, in words, or nothing when it does. */
function inputWhy() {
  const input = state.input;
  if (input.ok) return "";
  return t(input.why === "no-display" ? "input_no_display" : "input_wayland");
}

// Whether this device may look at the screen of this computer, and use its mouse and keyboard: ask every time, always, or never.
function ScreenPolicyRows({ device }) {
  const [policy, setPolicy] = useState(null);
  useEffect(() => { call("media_policy", { id: device.id }).then(setPolicy).catch(() => {}); }, [device.id]);
  if (!policy || !state.canHost) return null;
  const change = (patch) => call("media_policy_set", { id: device.id, ...patch }).then(setPolicy).catch(failed);
  const choices = (value, onChange) => html`<select value=${value} onChange=${(e) => onChange(e.target.value)}>
    <option value="ask">${t("policy_ask")}</option><option value="always">${t("policy_always")}</option><option value="never">${t("policy_never")}</option></select>`;
  return html`<${SettingRow} icon="device-desktop" title=${t("policy_screen")} sub=${t("policy_screen_sub")}>${choices(policy.screen, (v) => change({ screen: v }))}<//>
    <${SettingRow} icon="pointer" title=${t("policy_control")} sub=${t("policy_control_sub")}>${choices(policy.control, (v) => change({ control: v }))}<//>`;
}

/** The name of a device over its two rows. Nothing at all until the rows are there, so no empty card shows while they load. */
function PolicyBlock({ device }) {
  const [policy, setPolicy] = useState(null);
  useEffect(() => { call("media_policy", { id: device.id }).then(setPolicy).catch(() => {}); }, [device.id]);
  if (!policy) return null;
  return html`<div style="display:flex;flex-direction:column;gap:6px">
    <div class="small muted" style="padding-left:4px">${device.name}</div>
    <div class="card flush"><${ScreenPolicyRows} device=${device} /></div>
  </div>`;
}

/** The last answer about the ssh port of each computer, so a page that is opened again shows it at once. */
const sshSeen = new Map();

/** The name of the Wi-Fi this computer is on, or null when it is on none. */
function useWifiHere() {
  const [here, setHere] = useState(null);
  useEffect(() => {
    call("wifi_here").then(setHere).catch(() => {});
    let off;
    listen("wifi-here", setHere).then((f) => { off = f; });
    return () => off && off();
  }, []);
  return here;
}

/** Whether handing this computer's Wi-Fi to the device gives it something: when it has no Wi-Fi of its own, or is on another network
 *  whose name it says. A phone does not say the name of its network, and one on Wi-Fi is nearly always on this one (or far away, over
 *  Tailscale, where this network would be of no use). */
function wifiWorthSharing(device, here) {
  if (!here) return false;
  const net = device.status?.network;
  if (!net) return true;
  if (net.ssid) return net.ssid !== here;
  return net.kind !== "wifi";
}

/** Locks another device. Grey while it cannot, and a press says what is missing there; for a phone that opens the setting on it. */
function LockButton({ device }) {
  const lock = device.status?.lock;
  const press = () => {
    if (lock == null) return say(t("lock_update", device.name));
    if (lock) return call("lock_remote", { id: device.id }).catch((e) => say(String(e)));
    if (device.platform !== "android") return say(t("lock_cant", device.name));
    say(t("lock_access", device.name));
    call("features_open_on", { id: device.id, page: "accessibility" }).catch((e) => say(String(e)));
  };
  return html`<button class=${"btn" + (lock === true ? "" : " grey")} disabled=${!device.online} title=${t("lock_tip")} onClick=${press}>
    <${Icon} name="lock" size=${17} />${device.status?.locked ? t("lock_locked") : t("lock_title")}</button>`;
}

/** How a phone sounds, and one press to the next: sound, vibrate, do not disturb. Without access to the last one it is skipped, and said why. */
function SoundModeButton({ device }) {
  const mode = device.status?.sound;
  const canDnd = device.status?.soundDnd === true;
  const icon = { vibrate: "vibrate", silent: "volume-off", dnd: "moon" }[mode] || "volume";
  const title = { vibrate: t("sound_vibrate"), silent: t("sound_silent"), dnd: t("dnd"), sound: t("sound_on") }[mode] || t("sound_mode");
  const press = () => {
    if (mode == null) return say(t("sound_update", device.name));
    if (mode === "dnd" && !canDnd) {
      say(t("sound_access", device.name));
      return call("features_open_on", { id: device.id, page: "dnd-access" }).catch((e) => say(String(e)));
    }
    const next = mode === "sound" ? "vibrate" : mode === "dnd" || !canDnd ? "sound" : "dnd";
    if (mode !== "sound" && next === "sound" && !canDnd) say(t("sound_access", device.name));
    call("set_sound_mode", { id: device.id, mode: next }).catch((e) => say(String(e)));
  };
  return html`<button class=${"btn" + (mode && mode !== "sound" ? " on" : "")} disabled=${!device.online} title=${t("sound_tip")} onClick=${press}>
    <${Icon} name=${icon} size=${17} />${title}</button>`;
}

/** Finds the watch of a phone. It only talks to that phone, so it goes through there, and it rings or not as that phone says. */
/**
 * A group of the buttons of a device page, as the Mac has them: a card with a small heading and a row per button. Side by side when
 * there is room and under each other when there is not; pills as wide as their words wrapped into ragged lines.
 */
function ActionGroup({ title, wide, children }) {
  return html`<div class=${"agroup" + (wide ? " wide" : "")}><div class="agroup-title">${title}</div>${children}</div>`;
}

export function DevicePage({ device }) {
  const wifiHere = useWifiHere();
  const [ringing, setRinging] = useState(false);
  const players = device.online ? state.players[device.id] || [] : [];
  const transfers = state.transfers.filter((x) => x.peer === device.id).slice(0, 5);
  const ids = [device.id];

  const send = async () => { try { const result = await sendChecked("pick_and_send", { ids }); if (result) afterSend(result); } catch (e) { failed(e); } };
  const clipboard = async () => {
    try { await call("send_clipboard", { ids }); say(t("clipboard_sent")); }
    catch (e) { failed(e === "no-text" ? t("no_text") : e); }
  };
  const ring = async () => { const on = !ringing; setRinging(on); try { await call("ring", { id: device.id, on }); } catch (e) { failed(e); setRinging(false); } };
  const setting = (patch) => call("set_device_settings", {
    id: device.id, clipboard: device.clipboard, autoAccept: device.autoAccept, notifications: device.notifications, ...patch,
  }).catch(failed);
  const battery = device.status && device.status.battery;
  const hasCap = (cap) => Array.isArray(device.caps) && device.caps.includes(cap);
  // Why this computer's Wi-Fi is no use to that device now, said when the grey button is pressed.
  const wifiWhy = !hasCap("wifi.join") ? t("wifi_cant", device.name)
    : wifiWorthSharing(device, wifiHere) ? null
    : wifiHere ? t("wifi_already", device.name) : t("wifi_not_here");
  // A second screen that is shown here from this device, and a screen that this computer made for it: each button then says how to stop.
  const displayOn = state.displays.some((d) => d.peer === device.id);
  const extendOn = state.hosting.some((h) => h.peer === device.id && h.extend);
  const webcamOn = state.webcams.some((w) => w.peer === device.id);
  const isComputerEarly = device.platform === "macos" || device.platform === "windows" || device.platform === "linux";
  const show = (kind) => call("live_start", { id: device.id, kind, name: device.name, computer: isComputerEarly, mac: device.platform === "macos" }).catch(failed);
  // A computer that answers on the ssh port can be logged in to from here. The button is grey, with the reason, when it does not.
  const isComputer = device.platform === "macos" || device.platform === "windows" || device.platform === "linux";
  // What was found the last time is shown at once, and looked at again quietly: a button that starts grey and lights up a moment later
  // reads as broken. Until it has been looked at once it is taken to be there, and a press finds the address itself.
  const [sshAddress, setSshAddress] = useState(() => sshSeen.get(device.id) || null);
  const [sshChecked, setSshChecked] = useState(() => sshSeen.has(device.id));
  useEffect(() => {
    let current = true;
    if (isComputer && device.online) {
      call("ssh_probe", { id: device.id }).then((address) => { sshSeen.set(device.id, address || null); if (current) { setSshAddress(address || null); setSshChecked(true); } }).catch(() => { if (current) setSshChecked(true); });
    } else {
      setSshAddress(null);
      setSshChecked(true);
    }
    return () => { current = false; };
  }, [device.id, device.online]);
  const sshReady = device.online && (sshAddress || !sshChecked);
  const openSsh = async () => {
    const address = sshAddress || (await call("ssh_probe", { id: device.id }).catch(() => null));
    if (!address) { setSshChecked(true); return say(sshReason); }
    call("ssh_open", { id: device.id, name: device.name, address }).catch(failed);
  };
  const sshReason = !device.online ? t("ssh_why_offline") : t("ssh_why_" + device.platform);

  const openMouse = () => set({ page: "settings", settingsWanted: { section: "mouse", at: Date.now() } });
  // The webcam of the phone. A group with one button in it took a whole line, so it sits with the screen, unless the phone
  // can also take a photo or a scan for this computer: then the three of them are the camera.
  const webcamButton = html`<button class=${"btn" + (webcamOn ? " on" : "") + (state.platform === "linux" ? "" : " grey")} disabled=${!device.online && !webcamOn} title=${t("webcam_tip")}
          onClick=${() => (webcamOn ? call("webcam_stop", { id: device.id }).catch(failed)
            : state.platform !== "linux" ? say(t("webcam_not_here"))
            : !hasCap("camera.host") ? say(t("live_update_phone"))
            : call("webcam_start", { id: device.id, name: device.name }).then(() => say(t("webcam_asked", device.name))).catch(failed))}>
          <${Icon} name=${webcamOn ? "circle-x" : "video"} size=${17} />${webcamOn ? t("webcam_stop") : t("webcam_use")}</button>`;

  return html`<div class="wrap">
    ${/* The head and what plays, side by side where there is room and under each other where there is not. */ null}
    <div class="headbox"><div class="headrow">
    <div class="card headcard" style=${device.online ? "--tint:var(--accent-soft);background-image:linear-gradient(var(--accent-soft),var(--accent-soft))" : ""}>
      <div class="head">
        <${DeviceArt} device=${device} />
        <div class="info grow">
          <div class="title ellipsis">${device.name}</div>
          <div class="chips">${deviceChips(device)}</div>
          ${!device.online && !device.quiet && html`<div class="small muted">${t("reconnecting")}</div>`}
        </div>
        ${battery && html`<${BatteryRing} battery=${battery} size=${72} connected=${device.online} />`}
      </div>
    </div>

    <${PlayersCard} device=${device} players=${players} />
    </div></div>

    <${Offers} device=${device} />

    <div class="agroups">
      <${ActionGroup} title=${t("group_share")}>
        <button class="btn accent" disabled=${!!device.quiet} title=${device.online ? t("drop_click") : t("send_files_away", device.name)} onClick=${send}><${Icon} name="send" size=${17} />${t("send_files")}</button>
        <button class="btn" disabled=${!device.online} title=${t("clipboard_tip", device.name)} onClick=${clipboard}><${Icon} name="clipboard" size=${17} />${t("send_clipboard")}</button>
        <button class=${"btn" + (wifiWhy ? " grey" : "")} disabled=${!device.online && !device.ble} title=${t("wifi_share_tip", device.name)} onClick=${() => (wifiWhy ? say(wifiWhy) : call("wifi_share", { id: device.id }).then(say).catch(failed))}>
          <${Icon} name="wifi" size=${17} />${t("wifi_share")}</button>
        <button class=${"btn" + (hasCap("files") || !device.online ? "" : " grey")} disabled=${!device.online} title=${t("browse_tip", device.name)} onClick=${() => (hasCap("files") ? set({ page: "files", selected: device.id }) : say(t("update_on", device.name)))}>
          <${Icon} name="folder-open" size=${17} />${t("browse_files")}</button>
      <//>
      ${(isComputer || device.platform === "android") && html`<${ActionGroup} title=${t("group_screen")}>
        ${isComputer && html`<button class=${"btn" + (hasCap("screen.host") || !device.online ? "" : " grey")} disabled=${!device.online} title=${t("host_view_tip")} onClick=${() => (hasCap("screen.host") ? show("screen") : say(t("host_off", device.name)))}>
          <${Icon} name="device-desktop" size=${17} />${t("host_view")}</button>`}
        ${isComputer && html`<button class=${"btn" + (displayOn ? " on" : hasCap("screen.extend") || !device.online ? "" : " grey")} disabled=${!device.online && !displayOn} title=${t("display_tip")}
          onClick=${() => (displayOn ? call("display_stop").catch(failed)
            : !hasCap("screen.extend") ? say(t("display_cant", device.name))
            : call("display_start", { id: device.id, name: device.name, mac: device.platform === "macos" }).catch(failed))}>
          <${Icon} name=${displayOn ? "circle-x" : "device-laptop"} size=${17} />${displayOn ? t("display_stop_screen") : t("display_use")}</button>`}
        <button class=${"btn" + (extendOn ? " on" : "")} disabled=${!device.online && !extendOn} title=${t("extend_tip")}
          onClick=${() => (extendOn ? call("display_offer_stop", { id: device.id }).catch(failed)
            : !hasCap("screen.extend.view") ? say(t("extend_update"))
            : !state.canExtend ? say(t("extend_cant_here"))
            : call("display_offer", { id: device.id }).then(() => say(t("extend_asked", device.name))).catch(failed))}>
          <${Icon} name=${extendOn ? "circle-x" : "device-desktop"} size=${17} />${extendOn ? t("extend_stop") : t("extend_to")}</button>
        ${device.platform === "android" && html`<button class="btn" disabled=${!device.online} onClick=${() => (hasCap("screen.host") ? show("screen") : say(t("live_update_phone")))}>
          <${Icon} name="device-mobile" size=${17} />${t("live_show_screen")}</button>`}
        ${device.platform === "android" && html`<button class="btn" disabled=${!device.online} title=${t("live_camera_tip")} onClick=${() => (hasCap("camera.host") ? show("camera") : say(t("live_update_phone")))}>
          <${Icon} name="camera" size=${17} />${t("live_show_camera")}</button>`}
        ${device.platform === "android" && !hasCap("capture") && webcamButton}
        <${LockButton} device=${device} />
      <//>`}
      ${device.platform === "android" && html`<${ActionGroup} title=${t("group_sound")}>
        <${OutputButton} device=${device} />
        <${MicButton} device=${device} />
        <button class=${"btn" + (ringing ? " on" : "")} disabled=${!device.online && !device.linked} onClick=${ring}>
          <${Icon} name=${ringing ? "bell-off" : "bell-ringing"} size=${17} />${ringing ? t("stop_sound") : t("play_sound")}</button>
        <${SoundModeButton} device=${device} />
      <//>`}
      ${isComputer && html`<${ActionGroup} title=${t("group_computer")}>
        <button class="btn" disabled=${!device.online} title=${t("ssh_title")} onClick=${() => (sshReady ? openSsh() : say(sshReason))}>
          <${Icon} name="terminal" size=${17} />${t("ssh_terminal")}</button>
        <button class=${"btn" + (device.status?.awake ? " on" : "")} disabled=${!device.online} title=${t("keep_awake_remote_tip")}
          onClick=${() => (device.status?.awake == null ? say(t("keep_awake_update", device.name))
            : call("keep_awake_remote", { id: device.id, on: !device.status.awake }).catch(failed))}>
          <${Icon} name="coffee" size=${17} />${device.status?.awake ? t("keep_awake_kept") : t("keep_awake_remote")}</button>
        <${OutputButton} device=${device} />
        <${PlaySoundButton} device=${device} />
      <//>`}
      ${device.platform === "android" && hasCap("capture") && html`<${ActionGroup} title=${t("group_camera")} wide>
        ${webcamButton}
        ${hasCap("capture") && html`<button class="btn" disabled=${!device.online} title=${t("insert_photo_tip")} onClick=${() => call("capture_request", { id: device.id, kind: "photo" }).catch(failed)}>
          <${Icon} name="camera" size=${17} />${t("insert_photo")}</button>
        <button class="btn" disabled=${!device.online} title=${t("insert_scan_tip")} onClick=${() => call("capture_request", { id: device.id, kind: "document" }).catch(failed)}>
          <${Icon} name="file" size=${17} />${t("insert_scan")}</button>`}
      <//>`}
    </div>

    ${isComputer && html`<${LastSeen} device=${device} />`}

    <div class=${"drop" + (state.dropping ? " over" : "") + (device.online ? " click" : " off")} role="button" tabindex="0"
      title=${t("drop_click")} onClick=${() => device.online && send()}
      onKeyDown=${(e) => { if ((e.key === "Enter" || e.key === " ") && device.online) { e.preventDefault(); send(); } }}>
      <${Icon} name="upload" size=${24} /><div class="drop-title">${t("drop_here")}</div>
      <div class="small">${t("drop_hint")}</div>
    </div>

    ${/* The menu of the row in the sidebar scrolls to here for Settings for this device. */ null}
    <h2 id="device-settings">${t("settings")}</h2>
    <div class="card flush">
      ${/* For the whole circle, set from any device. Never greyed: it is how an inactive device comes back. */ null}
      <${SettingRow} icon="power" title=${t("inactive_title")} sub=${device.inactive ? t("inactive_sub_off") : t("inactive_sub_on")} on=${!device.inactive}
        onChange=${(on) => call("set_inactive", { id: device.id, inactive: !on }).catch(failed)} />
      ${/* The shared mouse first and then where the device stands, which it uses, as on the Mac. */ null}
      <div class="setting link" role="button" tabindex="0" onClick=${() => openMouse()}
        onKeyDown=${(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); openMouse(); } }}>
        <${Icon} name="pointer" size=${20} /><div class="grow"><div class="t">${t("tab_mouse")}</div><div class="s">${t("mouse_link_sub")}</div></div><${Icon} name="chevron-right" size=${18} />
      </div>
      ${(isComputer || device.platform === "android") && html`<${SideRow} device=${device} />`}
      <${SettingRow} icon="clipboard" title=${t("sync_clipboard")} sub=${t("sync_clipboard_sub")} on=${device.clipboard} onChange=${(v) => setting({ clipboard: v })} />
      <${SettingRow} icon="bell" title=${t("show_its_notifications")} sub=${t("show_its_notifications_sub")} on=${device.notifications} onChange=${(v) => setting({ notifications: v })} />
      ${hasCap("screen.view") && html`<${ScreenPolicyRows} device=${device} />`}
      <${SettingRow} icon="download" title=${t("accept_automatically")} sub=${t("accept_automatically_sub")} on=${device.autoAccept} onChange=${(v) => setting({ autoAccept: v })} />
    </div>

    ${transfers.length > 0 && html`<h2>${t("recent")}</h2><div class="card flush">${transfers.map((x) => html`<${TransferRow} item=${x} key=${x.id} />`)}</div>`}

    <div class="card flush" style="margin-top:18px">
      <${SettingRow} icon="trash" title=${t("remove_device")} sub=${t("remove_device_sub")}>
        <button class="btn danger small" onClick=${() => set({ dialog: { kind: "remove", id: device.id } })}>${t("remove")}</button>
      <//>
    </div>
  </div>`;
}

/** The name of a watch: the one the person gave it on the phone, or the plain one in this language. */
export function watchName(device) {
  return (device.status && device.status.watch && device.status.watch.name) || t("watch");
}

/**
 * The watch of a phone as a device of its own. It only ever talks to that phone, so everything here goes by way of it, and what needs
 * the phone is grey and says why while the phone is away.
 */
export function WatchPage({ device }) {
  const watch = device.status && device.status.watch;
  const [insights, setInsights] = useState(null);
  // A switch shows what was pressed at once; the phone's status says what came of it a moment later and takes over.
  const [wanted, setWanted] = useState({});
  const settings = watch && watch.settings;
  useEffect(() => {
    call("health_insights", { offset: -new Date().getTimezoneOffset() }).then(setInsights).catch(() => setInsights(null));
  }, [state.health]);
  useEffect(() => setWanted({}), [JSON.stringify(settings)]);
  if (!watch || !watch.paired) return null;
  const reachable = device.online && watch.online;
  const why = device.online ? "" : t("watch_phone_away");
  const shown = settings && { ...settings, ...wanted };
  const change = (patch) => {
    setWanted((before) => ({ ...before, ...patch }));
    call("set_watch_settings", { id: device.id, ...patch }).catch(failed);
  };
  // Health as a page of its own in the window, with a way back here; in Settings it opened somewhere else entirely.
  const openHealth = (part) => set({ page: "health", healthPart: typeof part === "string" ? part : null });
  const toggle = (icon, key, title, sub) => html`<${SettingRow} icon=${icon} title=${t(title)} sub=${t(sub)} why=${why}>
    <${Switch} on=${shown[key]} label=${t(title)} disabled=${!device.online} onChange=${(on) => change({ [key]: on })} />
  <//>`;
  // Built like the page of the watch on the phone: Health near the top, then what it does, and at the bottom one row for what is set
  // for the watch itself (its name, the app on it and unpairing), as the page of a computer has on the phone.
  return html`<div class="wrap">
    <div class="card" style=${reachable ? "--tint:var(--accent-soft);background-image:linear-gradient(var(--accent-soft),var(--accent-soft))" : ""}>
      <div class="head">
        <span class="glyph" style="width:72px;height:72px;border-radius:50%;display:flex;align-items:center;justify-content:center;background:var(--accent-soft);color:var(--accent)"><${Icon} name="device-watch" size=${34} /></span>
        <div class="info grow">
          <div class="title ellipsis">${watchName(device)}</div>
          <div class="small muted">${t("watch_by_way_of", device.name)}</div>
          <div class="chips">
            ${!reachable && device.online && watch.bluetoothOff
              ? html`<${Chip} icon="bluetooth" tone="warn">${t("watch_bt_off", device.name)}<//>`
              : html`<${Chip} icon=${reachable ? "circle-check" : "device-watch"} tone=${reachable ? "ok" : ""}>${reachable ? t("connected") : t("watch_away")}<//>`}
            ${reachable && watch.sleeping && html`<${Chip} icon="moon" tone="accent">${t("watch_recording")}<//>`}
          </div>
        </div>
        ${watch.level != null && html`<${BatteryRing} battery=${{ level: watch.level, charging: !!watch.charging, powerSave: false }} size=${72} connected=${reachable} />`}
      </div>
    </div>

    <div class="card flush health-entry">
      <button class="health-entry-head" onClick=${openHealth} title=${t("health_open")}>
        <span class="health-entry-icon"><${Icon} name="heart" size=${20} /></span>
        <span class="grow"><span class="t">${t("tab_health")}</span><span class="s">${t("health_open_sub")}</span></span>
        <${Icon} name="chevron-right" size=${16} />
      </button>
      <${WatchGlance} i=${insights} records=${state.health} onPart=${openHealth} goal=${shown && shown.stepGoal} phone=${device.id} live=${reachable} />
    </div>

    <h2>${t("watch")}</h2>
    <${WatchActions} device=${device} reachable=${reachable} />

    <h2>${t("settings")}</h2>
    <div class="card flush">
      ${shown ? html`
        ${toggle("pointer", "mouse", "watch_mouse", "watch_mouse_sub")}
        ${toggle("heart", "heartAllDay", "watch_heart", "watch_heart_sub")}`
      // A phone with an older Tandem does not say them: a switch that shows off could be wrong, so none is shown.
      : html`<${SettingRow} icon="download" title=${t("watch_more_title")} sub=${t("watch_more_update", device.name)}><span></span><//>`}
    </div>

    ${shown && html`<h2>${t("watch_section_sleep")}</h2>
    <div class="card flush">
      ${toggle("moon", "sleepQuiet", "watch_quiet", "watch_quiet_sub")}
      ${toggle("alarm", "smartWake", "watch_wake", "watch_wake_sub")}
    </div>`}

    <div class="card flush" style="margin-top:18px">
      <${SettingRow} icon="settings" title=${t("watch_settings_title")} sub=${t("watch_settings_sub")}>
        <button class="btn small" onClick=${() => set({ dialog: { kind: "watch-settings", id: device.id } })}>${t("open")}</button>
      <//>
    </div>
  </div>`;
}

/**
 * What is set for the watch itself: its name, the Tandem on it, and unpairing it. A window of its own, so unpairing is never one click
 * away on the page that is used every day.
 */
export function WatchSettingsDialog({ dialog, close }) {
  const device = state.devices.find((x) => x.id === dialog.id);
  if (!device) return null;
  const why = device.online ? "" : t("watch_phone_away");
  return html`<div class="scrim" onClick=${(e) => e.target === e.currentTarget && close()}>
    <div class="dialog wide"><h2>${watchName(device)}</h2><p class="muted" style="margin-top:0">${t("watch_settings_title")}</p>
      <div class="card flush">
        <${SettingRow} icon="pencil" title=${t("watch_name")} sub=${t("watch_name_sub", watchName(device))} why=${why}>
          <button class="btn small" disabled=${!device.online} onClick=${() => set({ dialog: { kind: "rename-watch", id: device.id } })}>${t("rename")}</button>
        <//>
        <${SettingRow} icon="refresh" title=${t("watch_app_title")} sub=${t("watch_app_by_phone", device.name)}><span></span><//>
      </div>
      <div class="card flush" style="margin-top:12px">
        <${SettingRow} icon="trash" title=${t("watch_unpair")} sub=${t("watch_unpair_sub")} why=${why}>
          <button class="btn danger small" disabled=${!device.online} onClick=${() => set({ dialog: { kind: "unpair-watch", id: device.id } })}>${t("watch_unpair_button")}</button>
        <//>
      </div>
      <div style="text-align:right;margin-top:14px"><button class="btn" onClick=${close}>${t("done")}</button></div>
    </div></div>`;
}

/**
 * The step goal in a small window with a minus and a plus, saved only with Save: on the page itself every click changed it at once.
 * The goal is kept on the phone that has the watch.
 */
export function StepGoalDialog({ dialog, close }) {
  const device = state.devices.find((x) => x.id === dialog.id);
  const [goal, setGoal] = useState(dialog.goal);
  const shownGoal = goal.toLocaleString(language() === "nl" ? "nl" : "en");
  const save = () => {
    close();
    if (device) call("set_watch_settings", { id: device.id, stepGoal: goal }).catch(failed);
  };
  return html`<div class="scrim" onClick=${(e) => e.target === e.currentTarget && close()}>
    <div class="dialog"><h2>${t("watch_goal")}</h2><p class="muted" style="margin-top:0">${t("watch_goal_sub")}</p>
      <div class="goal big">
        <button class="btn" disabled=${goal <= STEP_GOAL_MIN} title=${t("watch_goal_less")} aria-label=${t("watch_goal_less")}
          onClick=${() => setGoal((g) => Math.max(STEP_GOAL_MIN, g - STEP_GOAL_STEP))}><${Icon} name="minus" size=${16} /></button>
        <span class="num">${shownGoal}</span>
        <button class="btn" disabled=${goal >= STEP_GOAL_MAX} title=${t("watch_goal_more")} aria-label=${t("watch_goal_more")}
          onClick=${() => setGoal((g) => Math.min(STEP_GOAL_MAX, g + STEP_GOAL_STEP))}><${Icon} name="plus" size=${16} /></button>
      </div>
      <div style="display:flex;gap:8px;justify-content:flex-end;margin-top:14px">
        <button class="btn" onClick=${close}>${t("cancel")}</button>
        <button class="btn accent" onClick=${save}>${t("save")}</button>
      </div></div></div>`;
}

/**
 * What the watch can do from here, as tiles that say what they are doing: one that is on says so, and stops with the same tile. The
 * phone says which computer the watch steers, so this one knows whether that is itself.
 */
function WatchActions({ device, reachable }) {
  const watch = device.status.watch;
  const away = reachable ? "" : t("watch_away");
  const mouse = reachable ? watch.mouse : null;
  const here = mouse && state.self && mouse.target === state.self.id;
  const inAir = here && !mouse.table, onTable = here && mouse.table;
  const other = mouse && !here ? ((state.devices.find((d) => d.id === mouse.target) || {}).name || t("watch_other_computer")) : null;
  const go = (command, args) => call(command, { id: device.id, ...args }).catch(failed);
  const tile = (icon, title, sub, on, why, press) => html`<button class=${"card watch-tile" + (on ? " on" : "")} disabled=${!!why} title=${why} onClick=${press}>
    <span class="watch-tile-icon"><${Icon} name=${icon} size=${18} /></span>
    <span class="grow"><span class="t">${title}</span><span class="s">${sub}</span></span>
  </button>`;
  return html`<div class="watch-tiles">
    ${tile(watch.ringing ? "bell-off" : "device-watch", watch.ringing ? t("stop_sound") : t("play_sound"),
      watch.ringing ? t("watch_ringing_now") : t("watch_rings_silent"), watch.ringing, away, () => go("ring_watch", { on: !watch.ringing }))}
    ${tile("pointer", inAir ? t("watch_mouse_stop") : t("watch_as_mouse"),
      inAir ? t("watch_mouse_here") : other ? t("watch_mouse_other", other) : t("watch_mouse_how"), inAir, away,
      () => (inAir ? go("stop_watch_mouse") : go("start_watch_mouse", { table: false })))}
    ${tile("walk", onTable ? t("watch_table_stop") : t("watch_table"),
      onTable ? t("watch_table_here") : t("watch_table_how"), onTable, away,
      () => (onTable ? go("stop_watch_mouse") : go("start_watch_mouse", { table: true })))}
    ${tile("device-mobile", t("open_device", device.name), t("watch_open_phone"), false, "", () => set({ selected: device.id, page: "device" }))}
  </div>`;
}

/** The step goals the phone offers, so both say the same. */
const STEP_GOAL_MIN = 2000;
const STEP_GOAL_MAX = 30000;
const STEP_GOAL_STEP = 500;

// ---- Shared, notifications, settings --------------------------------------------------

// ---- Clipboard history ------------------------------------------------------------------

export function ClipboardPage() {
  const [query, setQuery] = useState("");
  const [items, setItems] = useState([]);
  // The items that are shown in full: a long text is cut after a few lines until it is opened.
  const isLong = (text) => text.length > 160 || text.split("\n").length > 4;
  const load = () => call("clip_history_search", { query }).then(setItems).catch(failed);
  useEffect(() => { load(); }, [query]);
  useEffect(() => { let off; listen("clip-history", load).then((f) => { off = f; }); return () => off && off(); }, [query]);
  const ago = (ms) => {
    const minutes = Math.max(0, Math.round((Date.now() - ms) / 60000));
    if (minutes < 1) return t("just_now");
    if (minutes < 60) return t("minutes_ago", minutes);
    const hours = Math.round(minutes / 60);
    return hours < 24 ? t("hours_ago", hours) : t("days_ago", Math.round(hours / 24));
  };
  const copy = async (item) => { try { await call("clip_history_copy", { id: item.id }); say(t("copied")); } catch (e) { failed(e); } };
  return html`<div class="wrap">
    <div style="display:flex;align-items:flex-end;gap:12px">
      <div class="grow"><h1>${t("title_clipboard")}</h1><p class="lead">${t("lead_clipboard")}</p></div>
      ${items.length > 0 && html`<button class="btn" onClick=${() => call("clip_history_clear", { keepPinned: true })}><${Icon} name="trash" size=${17} />${t("clear_all_but_kept")}</button>`}
    </div>
    <input type="search" placeholder=${t("search")} value=${query} onInput=${(e) => setQuery(e.target.value)}
      style="margin:10px 0;width:100%;box-sizing:border-box;padding:9px 16px;border-radius:999px;border:1px solid rgba(128,128,128,0.35);background:transparent;color:inherit;font:inherit;outline:none" />
    ${items.length === 0
      ? html`<div class="card empty"><${Icon} name="clipboard" size=${34} /><div>${query ? t("nothing_matches") : t("nothing_yet")}</div></div>`
      : html`<div class="card flush">${items.map((item) => html`<div class="item" key=${item.id}>
          <div class="grow" style="cursor:pointer;min-width:0" onClick=${() => copy(item)}>
            <div class=${"cliptext" + (isLong(item.text) ? " long" : "")} title=${isLong(item.text) ? t("drag_to_enlarge") : ""} onClick=${(e) => { if (window.getSelection().toString()) e.stopPropagation(); }}>${item.text}</div>
            <div class="small muted">${[item.from, ago(item.at_ms), isLong(item.text) ? t("n_characters", item.text.length) : ""].filter(Boolean).join(" · ")}</div>
          </div>
          <div class="item-actions">
            <button class="iconbtn" title=${t("copy_again")} onClick=${() => copy(item)}><${Icon} name="copy" size=${16} /></button>
            <button class=${"iconbtn" + (item.pinned ? " on" : "")} title=${item.pinned ? t("let_go") : t("keep_this")} onClick=${() => call("clip_history_pin", { id: item.id })}><${Icon} name="pin" size=${16} /></button>
            <button class="iconbtn danger" title=${t("remove")} onClick=${() => call("clip_history_remove", { id: item.id })}><${Icon} name="x" size=${16} /></button>
          </div>
        </div>`)}</div>`}
  </div>`;
}

// ---- The files of another device ----------------------------------------------------------

const KINDS = {
  all: () => true,
  folders: (e) => e.dir,
  images: (e) => !e.dir && /\.(jpe?g|png|gif|webp|heic|bmp|svg)$/i.test(e.name),
  video: (e) => !e.dir && /\.(mp4|mov|mkv|avi|webm|m4v)$/i.test(e.name),
  documents: (e) => !e.dir && /\.(pdf|docx?|xlsx?|pptx?|txt|md|rtf|odt|csv)$/i.test(e.name),
};

function sizeText(n) {
  if (n < 1024) return n + " B";
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024, i = 0;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return v.toFixed(v < 10 ? 1 : 0) + " " + units[i];
}

export function FilesPage() {
  const device = state.devices.find((d) => d.id === state.selected);
  const [path, setPath] = useState("/");
  const [entries, setEntries] = useState([]);
  // The shared folders, for whether the open one may be written to.
  const [roots, setRoots] = useState([]);
  // A file of a kind that can start a program, waiting for the person to say it may be opened.
  const [asking, setAsking] = useState(null);
  const [problem, setProblem] = useState("");
  const [loading, setLoading] = useState(false);
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState("all");
  const [picked, setPicked] = useState(new Set());
  const range = useRef({ anchor: null, base: new Set() });
  const [busy, setBusy] = useState(false);
  // How far the copy into the download folder is (browse.rs sends it), for the bar above the list.
  const [copying, setCopying] = useState(null);
  useEffect(() => { let off; listen("fs-progress", setCopying).then((f) => { off = f; }); return () => off && off(); }, []);
  // The files as a place in the sidebar of the file manager (sidebar.rs): GVfs and a GTK bookmark on Linux. Windows says why not yet.
  const [inSidebar, setInSidebar] = useState(false);
  useEffect(() => { if (device) call("files_sidebar", { id: device.id }).then(setInSidebar).catch(() => {}); }, [device && device.id]);
  if (!device) return html`<div class="wrap"><div class="card empty">${t("nothing_yet")}</div></div>`;

  const open = async (next) => {
    setLoading(true); setProblem("");
    try {
      let target = next;
      if (target === "/") {
        const roots = await call("fs_roots", { id: device.id });
        setRoots(roots);
        // With one shared folder there is nothing to choose: look inside it.
        if (roots.length === 1) target = "/" + roots[0].name;
        else { setEntries(roots.map((r) => ({ name: r.name, dir: true, size: 0, modifiedMs: 0, readonly: !r.write }))); setPath("/"); setPicked(new Set()); setLoading(false); return; }
      }
      setEntries(await call("fs_list", { id: device.id, path: target }));
      setPath(target); setPicked(new Set()); setQuery("");
    } catch (e) { setProblem(String(e)); }
    setLoading(false);
  };
  useEffect(() => { open("/"); }, [device.id]);

  const parts = path.split("/").filter(Boolean);
  const join = (name) => (path === "/" ? "" : path) + "/" + name;
  const root = roots.find((r) => r.name === parts[0]);
  const writable = !!(root && root.write) && parts.length > 0;
  const refresh = async () => { try { setEntries(await call("fs_list", { id: device.id, path })); } catch (e) { setProblem(String(e)); } };
  // Files and folders of this computer into the open folder; a name that is taken there gets a number.
  const upload = async (paths, picked) => {
    if (!paths && !picked) return;
    if (!writable) { say(t("files_readonly", device.name)); return; }
    setBusy(true);
    try {
      const result = picked ? await call("fs_put_pick", { id: device.id, folder: path }) : await call("fs_put", { id: device.id, folder: path, paths });
      if (result.sent) say(t("uploaded_n", result.sent));
      await refresh();
    } catch (e) { failed(e); }
    setBusy(false); setCopying(null);
  };
  useEffect(() => {
    filesFolder.current = parts.length ? { id: device.id, put: (paths) => upload(paths) } : null;
    return () => { filesFolder.current = null; };
  });
  // Opens a file here. A kind that can start a program comes back with a question first, asked in the card above the list.
  const openFile = async (entry, confirmed = false) => {
    setAsking(null); setBusy(true);
    try {
      const result = await call("fs_open", { id: device.id, path: join(entry.name), confirmed });
      if (result.ask) setAsking({ entry, name: result.name });
    } catch (e) { failed(e); }
    setBusy(false); setCopying(null);
  };
  const shown = entries.filter((e) => KINDS[kind](e) && query.toLowerCase().split(/\s+/).filter(Boolean).every((w) => e.name.toLowerCase().includes(w)));
  // A click chooses one row; with shift, everything from the row clicked last to this one, keeping what was chosen before that.
  const pick = (name, event) => {
    const names = shown.map((e) => e.name);
    const from = names.indexOf(range.current.anchor);
    if (event && event.shiftKey && from >= 0) {
      const to = names.indexOf(name);
      setPicked(new Set([...range.current.base, ...names.slice(Math.min(from, to), Math.max(from, to) + 1)]));
      return;
    }
    const next = new Set(picked);
    next.has(name) ? next.delete(name) : next.add(name);
    range.current = { anchor: name, base: next };
    setPicked(next);
  };
  const chosen = entries.filter((e) => picked.has(e.name));
  const toggleSidebar = async () => {
    setBusy(true);
    try {
      const on = await call("files_sidebar", { id: device.id, on: !inSidebar });
      setInSidebar(on);
      if (on) say(t("sidebar_added"));
    } catch (e) { failed(e); }
    setBusy(false);
  };
  const download = async () => {
    setBusy(true);
    try {
      const result = await call("fs_get", { id: device.id, paths: chosen.map((e) => join(e.name)), folders: chosen.map((e) => e.dir) });
      say(t("downloaded_n", result.files));
      setPicked(new Set());
    } catch (e) { failed(e); }
    setBusy(false); setCopying(null);
  };

  return html`<div class="wrap">
    <div style="display:flex;align-items:center;gap:10px">
      <button class="btn small" onClick=${() => set({ page: "device" })}><${Icon} name="chevron-left" size=${16} />${t("back")}</button>
      <div class="grow"><h1 style="margin:0">${t("files_on", device.name)}</h1></div>
      <button class=${"btn small" + (state.platform === "linux" ? "" : " grey")} disabled=${busy || (!device.online && !inSidebar)} onClick=${toggleSidebar}
        title=${t("sidebar_hint")}><${Icon} name="pin" size=${16} />${inSidebar ? t("sidebar_remove") : t("sidebar_add")}</button>
      ${writable && html`<button class="btn small" disabled=${busy || !device.online} title=${t("upload_hint")} onClick=${() => upload(null, true)}><${Icon} name="upload" size=${16} />${t("upload")}</button>`}
      ${chosen.length > 0 && html`<button class="btn accent" disabled=${busy} onClick=${download}><${Icon} name="download" size=${17} />${t("download_n", chosen.length)}</button>`}
    </div>
    <div class="small" style="margin:8px 0;display:flex;gap:4px;flex-wrap:wrap;align-items:center">
      <a href="#" onClick=${(e) => { e.preventDefault(); open("/"); }}>${t("folders")}</a>
      ${parts.map((part, i) => html`<span class="muted">/</span><a href="#" onClick=${(e) => { e.preventDefault(); open("/" + parts.slice(0, i + 1).join("/")); }}>${part}</a>`)}
    </div>
    <div style="display:flex;gap:8px;flex-wrap:wrap;margin-bottom:8px">
      <input type="search" placeholder=${t("search_folder")} value=${query} onInput=${(e) => setQuery(e.target.value)}
        style="flex:1;min-width:160px;padding:9px 16px;border-radius:999px;border:1px solid rgba(128,128,128,0.35);background:transparent;color:inherit;font:inherit;outline:none" />
      ${Object.keys(KINDS).map((k) => html`<button class=${"btn small" + (kind === k ? " accent" : "")} onClick=${() => setKind(k)}>${t("kind_" + k)}</button>`)}
    </div>
    ${problem && html`<div class="card"><div class="small" style="color:var(--danger,#d33)">${problem}</div></div>`}
    ${asking && html`<div class="banner" role="alertdialog">
      <${Icon} name="alert-triangle" size=${20} />
      <div class="grow"><div style="font-weight:600">${t("open_risky_title", asking.name)}</div><div class="small muted">${t("open_risky_body", device.name)}</div></div>
      <button class="btn small" onClick=${() => setAsking(null)}>${t("cancel")}</button>
      <button class="btn small danger" onClick=${() => openFile(asking.entry, true)}>${t("open")}</button>
    </div>`}
    ${busy && copying && html`<div class="card flush"><div class="item">
      <${Icon} name="arrow-down" size=${18} />
      <div class="grow">
        <div class="ellipsis" style="font-weight:500">${copying.name}</div>
        <div class="small muted ellipsis">${copying.count > 1 ? t("n_of_m", copying.number, copying.count) + " · " : ""}${fmtSize(copying.done)} / ${fmtSize(copying.total)}</div>
        <div class="prog"><i style=${`width:${copying.total ? Math.min(100, Math.round((copying.done / copying.total) * 100)) : 0}%`}></i></div>
      </div>
    </div></div>`}
    ${loading ? html`<div class="card empty">${t("looking")}</div>`
      : shown.length === 0 ? html`<div class="card empty"><${Icon} name="files" size=${34} /><div>${entries.length ? t("nothing_matches") : t("folder_empty")}</div></div>`
      : html`<div class="card flush">${shown.map((e) => html`<div class="item" key=${e.name}>
          <button class="btn small" style=${"width:30px;height:30px;padding:0;border-radius:999px;justify-content:center;" + (picked.has(e.name) ? "background:var(--accent, #5b5bd6);color:#fff;border-color:transparent" : "")} title=${t("select")} onMouseDown=${noTextPick} onClick=${(ev) => pick(e.name, ev)}>
            ${picked.has(e.name) ? html`<${Icon} name="check" size=${15} />` : html`<${Icon} name=${e.dir ? "folder-open" : "file"} size=${15} />`}
          </button>
          <div class="grow" style="cursor:pointer;min-width:0" onMouseDown=${noTextPick} onClick=${(ev) => (e.dir && !ev.shiftKey ? open(join(e.name)) : pick(e.name, ev))}>
            <div class="ellipsis">${e.name}</div>
            <div class="small muted">${e.dir ? t("folder") : sizeText(e.size)}${e.modifiedMs ? " · " + new Date(e.modifiedMs).toLocaleDateString() : ""}</div>
          </div>
          ${!e.dir && parts.length > 0 && html`<div class="item-actions">
            <button class="iconbtn" title=${t("open_here")} disabled=${busy} onClick=${() => openFile(e)}><${Icon} name="external-link" size=${16} /></button>
          </div>`}
        </div>`)}</div>`}
  </div>`;
}

// What a file is, by the end of its name.
const SHARED_KINDS = {
  pictures: /\.(jpe?g|png|gif|heic|heif|webp|bmp|tiff?|svg|raw|dng|cr2|nef|arw)$/i,
  videos: /\.(mp4|mov|mkv|avi|webm|m4v|3gp|mts)$/i,
  audio: /\.(mp3|m4a|wav|flac|aac|ogg|opus|aiff)$/i,
  documents: /\.(pdf|docx?|xlsx?|pptx?|txt|md|rtf|odt|ods|odp|csv|pages|numbers|key|epub)$/i,
  archives: /\.(zip|rar|7z|tar|gz|tgz|bz2|xz|dmg|iso|apk|pkg|deb|rpm|appimage)$/i,
};
const kindOf = (name) => Object.keys(SHARED_KINDS).find((k) => SHARED_KINDS[k].test(name)) || "other";

/** A shift-click chooses rows; without this the browser also selects the text between them. */
const noTextPick = (e) => { if (e.shiftKey) e.preventDefault(); };

/** A small button that opens a list to choose from. It is coloured while something other than "all" is chosen. */
function FilterChip({ icon, label, active, options, value, onPick }) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!open) return undefined;
    const away = () => setOpen(false);
    // Closed by a press anywhere else; the press on the chip itself is dealt with by the chip.
    setTimeout(() => document.addEventListener("click", away), 0);
    return () => document.removeEventListener("click", away);
  }, [open]);
  return html`<div class="chipwrap">
    <button class=${"chip" + (active ? " on" : "")} onClick=${(e) => { e.stopPropagation(); setOpen(!open); }}>
      <${Icon} name=${icon} size=${15} /><span>${label}</span><${Icon} name="arrow-down" size=${13} />
    </button>
    ${open && html`<div class="chipmenu">
      ${options.map((o) => html`<button class=${"chipitem" + (o.key === value ? " on" : "")} onClick=${() => { onPick(o.key); setOpen(false); }}>
        <span class="grow">${o.label}</span>${o.key === value && html`<${Icon} name="check" size=${15} />`}
      </button>`)}
    </div>`}
  </div>`;
}

export function SharedPage() {
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState("all");
  const [direction, setDirection] = useState("all");
  const [peer, setPeer] = useState("all");
  const [period, setPeriod] = useState("always");
  const [onlyFailed, setOnlyFailed] = useState(false);
  // Rows chosen with Ctrl or Shift, to open, remove or trash at once. While any is chosen a click chooses instead of opening.
  const [chosen, setChosen] = useState(new Set());
  const range = useRef({ anchor: null, kept: new Set() });
  // With room for it, a click picks a file to show beside the list and a double click opens it; without, a click opens it.
  const wide = useWide();
  const [pickedId, setPickedId] = useState(null);
  const day = 86400000;
  const within = { today: day, week: 7 * day, month: 30 * day };
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const items = state.transfers.filter((x) =>
    (kind === "all" || kindOf(x.name) === kind)
    && (direction === "all" || (direction === "received") === !!x.incoming)
    && (peer === "all" || x.peer === peer)
    && (period === "always" || Date.now() - (x.startedAt || 0) < within[period])
    && (!onlyFailed || x.state === "failed")
    && words.every((w) => x.name.toLowerCase().includes(w)));
  const filtering = kind !== "all" || direction !== "all" || peer !== "all" || period !== "always" || onlyFailed || query;
  const peers = [...new Set(state.transfers.map((x) => x.peer))].map((id) => ({ key: id, label: (state.devices.find((d) => d.id === id) || {}).name || "?" }));
  const clear = () => { setQuery(""); setKind("all"); setDirection("all"); setPeer("all"); setPeriod("always"); setOnlyFailed(false); };
  const kinds = ["all", "pictures", "videos", "audio", "documents", "archives", "other"].map((k) => ({ key: k, label: t("kind_" + k) }));
  const directions = ["all", "received", "sent"].map((k) => ({ key: k, label: t("dir_" + k) }));
  const periods = ["always", "today", "week", "month"].map((k) => ({ key: k, label: t("period_" + k) }));
  const nameOf = (list, key, fallback) => (list.find((o) => o.key === key) || { label: fallback }).label;
  // What is no longer shown cannot stay chosen.
  const shownIds = items.map((x) => x.id);
  const picked = items.filter((x) => chosen.has(x.id));
  useEffect(() => {
    if (picked.length !== chosen.size) setChosen(new Set(picked.map((x) => x.id)));
  }, [shownIds.join("|")]);
  useEffect(() => {
    const key = (e) => { if (e.key === "Escape" && chosen.size > 0) setChosen(new Set()); };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [chosen.size]);
  const clicked = (item, e) => {
    const r = range.current;
    if (e.shiftKey && r.anchor && shownIds.includes(r.anchor)) {
      const a = shownIds.indexOf(r.anchor), b = shownIds.indexOf(item.id);
      setChosen(new Set([...r.kept, ...shownIds.slice(Math.min(a, b), Math.max(a, b) + 1)]));
      return;
    }
    if (e.ctrlKey || e.metaKey || e.shiftKey || chosen.size > 0) {
      const next = new Set(chosen);
      next.has(item.id) ? next.delete(item.id) : next.add(item.id);
      setChosen(next);
      range.current = { anchor: item.id, kept: next };
      return;
    }
    range.current = { anchor: item.id, kept: new Set() };
    if (wide) return setPickedId(item.id);
    openItem(item);
  };
  const openItem = (item) => { if (item.state === "done" && item.location) call("open_path", { path: item.location }).catch(failed); };
  const shown = wide && items.length ? items.find((x) => x.id === pickedId) || items[0] : null;
  // What the three tiles at the top say: today, what is waiting for an answer, and what went wrong.
  const today = state.transfers.filter((x) => Date.now() - (x.startedAt || 0) < day);
  const todayBytes = today.filter((x) => x.state === "done").reduce((n, x) => n + (x.total || 0), 0);
  const failedCount = state.transfers.filter((x) => x.state === "failed").length;
  const offer = state.offers[0];
  const openable = picked.filter((x) => x.state === "done" && x.location);
  const trashable = picked.filter((x) => x.state === "done" && x.incoming && x.location);
  const removeChosen = () => call("transfers_remove", { ids: [...chosen] }).then(() => {
    set({ transfers: state.transfers.filter((x) => !(chosen.has(x.id) && x.state !== "active")) });
    setChosen(new Set());
  }).catch(failed);
  const trashChosen = () => {
    if (!trashable.length) return say(t("trash_none"));
    if (!confirm(t("trash_confirm", trashable.length))) return;
    call("transfers_trash", { ids: trashable.map((x) => x.id) }).then((moved) => {
      set({ transfers: state.transfers.filter((x) => !moved.includes(x.id)) });
      setChosen(new Set([...chosen].filter((id) => !moved.includes(id))));
      if (moved.length < trashable.length) say(t("trash_some_failed"));
    }).catch(failed);
  };
  return html`<div class="wrap shared">
    <div style="display:flex;align-items:center;gap:12px">
      <h1 class="grow">${t("title_shared")}</h1>
      <button class="btn" onClick=${() => call("open_downloads").catch(failed)}><${Icon} name="folder-open" size=${17} />${t("open_folder")}</button>
    </div>
    <${UnderwaySection} />
    ${state.transfers.length === 0 && !offer
      ? (state.halfway.length === 0 && state.underway.length === 0 && html`<div class="card empty"><${Icon} name="files" size=${34} /><div>${t("nothing_yet")}</div></div>`)
      : html`
        <div class="tiles">
          <button class=${"tile t1 click" + (period === "today" ? " on" : "")} aria-pressed=${period === "today"} onClick=${() => setPeriod(period === "today" ? "always" : "today")}>
            <span class="tk">${t("period_today")}</span><span class="big">${today.length}</span><span class="ts">${t("shared_today_sub", fmtSize(todayBytes))}</span>
          </button>
          <div class="tile t2">
            <span class="tk">${t("shared_waiting")}</span>
            <div class="tw"><span class="big">${state.offers.length}</span>
              ${offer ? html`<span class="grow"><span class="tn ellipsis">${offer.items[0].name}${offer.items.length > 1 ? " +" + (offer.items.length - 1) : ""}</span>
                <span class="ts ellipsis">${fmtSize(offer.items.reduce((n, i) => n + (i.size || 0), 0))} · ${offer.fromName}</span></span>` : html`<span class="ts">${t("shared_waiting_none")}</span>`}</div>
            ${offer && html`<div class="tb">
              <button class="btn small accent" onClick=${() => call("accept_offer", { from: offer.from, offer: offer.offer }).catch(failed)}>${t("accept")}</button>
              <button class="btn small" onClick=${() => call("decline_offer", { from: offer.from, offer: offer.offer }).catch(failed)}>${t("decline")}</button></div>`}
          </div>
          <button class=${"tile t3 click" + (onlyFailed ? " on" : "")} aria-pressed=${onlyFailed} onClick=${() => setOnlyFailed(!onlyFailed)}>
            <span class="tk">${t("failed")}</span><span class="big">${failedCount}</span><span class="ts">${t("shared_failed_sub")}</span>
          </button>
        </div>
        <input type="search" class="searchfield" placeholder=${t("search_name")} value=${query} onInput=${(e) => setQuery(e.target.value)} />
        <div class="chips">
          <${FilterChip} icon="files" label=${nameOf(kinds, kind, t("filter_type"))} active=${kind !== "all"} options=${kinds} value=${kind} onPick=${setKind} />
          <${FilterChip} icon="devices" label=${peer === "all" ? t("filter_device") : nameOf(peers, peer, "?")} active=${peer !== "all"}
            options=${[{ key: "all", label: t("all_devices") }, ...peers]} value=${peer} onPick=${setPeer} />
          <${FilterChip} icon="arrow-down" label=${direction === "all" ? t("filter_direction") : nameOf(directions, direction, "")} active=${direction !== "all"} options=${directions} value=${direction} onPick=${setDirection} />
          <${FilterChip} icon="hourglass" label=${period === "always" ? t("filter_when") : nameOf(periods, period, "")} active=${period !== "always"} options=${periods} value=${period} onPick=${setPeriod} />
          ${filtering && html`<button class="chip" onClick=${clear}><${Icon} name="x" size=${15} /><span>${t("clear_filters")}</span></button>`}
        </div>
        ${items.length === 0
          ? html`<div class="card empty"><${Icon} name="files" size=${34} /><div>${t("nothing_matches")}</div></div>`
          : html`${chosen.size > 0 && html`<div class="chosenbar">
              <b class="grow">${t("n_chosen", chosen.size)}</b>
              <button class="btn small" onClick=${() => setChosen(chosen.size === items.length ? new Set() : new Set(shownIds))}>${t(chosen.size === items.length ? "choose_none" : "choose_all")}</button>
              <button class=${"btn small" + (openable.length ? "" : " dim")} onClick=${() => openable.length ? openable.forEach((x) => call("open_path", { path: x.location }).catch(failed)) : say(t("open_none"))}>${t("open")}</button>
              <button class="btn small" onClick=${removeChosen}>${t("remove_from_list")}</button>
              <button class=${"btn small danger" + (trashable.length ? "" : " dim")} onClick=${trashChosen}><${Icon} name="trash" size=${15} />${t("move_to_trash")}</button>
              <button class="ib" title=${t("stop_choosing")} onClick=${() => setChosen(new Set())}><${Icon} name="x" size=${17} /></button>
            </div>`}
            <div class="sharedsplit">
              <div class="card flush table">
                <div class="thead"><span class="hk"></span><span class="grow">${t("col_name")}</span><span class="col size">${t("col_size")}</span><span class="col when">${t("col_when")}</span><span class="col state">${t("col_state")}</span><span class="hm"></span></div>
                ${items.map((x) => html`<${TransferRow} item=${x} key=${x.id} columns=${true} chosen=${chosen.has(x.id)} selected=${shown && shown.id === x.id} onClick=${(e) => clicked(x, e)} onDblClick=${() => openItem(x)} />`)}
              </div>
              ${shown && html`<${SharedDetail} item=${shown} />`}
            </div>`}`}
  </div>`;
}

export function NotificationsPage() {
  const list = state.notifications;
  return html`<div class="wrap">
    <div style="display:flex;align-items:flex-end;gap:12px">
      <div class="grow"><h1>${t("title_notifications")}</h1><p class="lead">${t("lead_notifications")}</p></div>
      ${list.length > 0 && html`<button class="btn" onClick=${() => { call("clear_notifications"); set({ notifications: [] }); }}><${Icon} name="trash" size=${17} />${t("clear_all")}</button>`}
    </div>
    ${list.length === 0
      ? html`<div class="card empty"><${Icon} name="bell" size=${34} /><div style="font-weight:600">${t("no_notifications")}</div><div class="small">${t("no_notifications_sub")}</div></div>`
      : html`<div class="card flush">${list.map((n) => html`<div class="item" key=${n.device + n.key}>
          <span class="glyph on" style="width:34px;height:34px"><${Icon} name="bell" size=${16} /></span>
          <div class="grow">
            <div style="display:flex;gap:8px"><span class="small muted" style="font-weight:600">${n.appName}</span><span class="grow"></span><span class="small faint">${ago(n.ts)}</span></div>
            ${n.title && html`<div style="font-weight:600">${n.title}</div>`}
            ${n.text && html`<div class="muted">${n.text}</div>`}
            <div class="small faint">${n.deviceName}</div>
            ${n.buttons?.length > 0 && html`<${NotificationButtons} n=${n} />`}
          </div>
        </div>`)}</div>`}
  </div>`;
}

/** The buttons the notification has on the phone, which press them there, and a field for one that answers. */
function NotificationButtons({ n }) {
  const [replying, setReplying] = useState(null);
  const [text, setText] = useState("");
  const [done, setDone] = useState("");
  const field = useRef(null);
  useEffect(() => { if (replying && field.current) field.current.focus(); }, [replying]);
  const press = async (button, reply = null) => {
    await call("notification_action", { device: n.device, key: n.key, button: button.id, reply });
    setReplying(null);
    setText("");
    setDone(reply === null ? t("notification_pressed", button.title) : t("notification_replied"));
  };
  const send = () => { if (text.trim()) press(replying, text.trim()); };
  if (done) return html`<div class="small faint" style="margin-top:6px">${done}</div>`;
  return html`<div style="margin-top:8px">
    ${!replying && html`<div style="display:flex;gap:6px;flex-wrap:wrap">
      ${n.buttons.slice(0, 3).map((b) => html`<button class="btn small" key=${b.id}
        onClick=${() => (b.isReply ? setReplying(b) : press(b))}>${b.isReply && html`<${Icon} name="message" size=${13} />`}${b.title}</button>`)}
    </div>`}
    ${replying && html`<div class="sms-field notification-reply">
      <textarea ref=${field} rows="1" placeholder=${replying.title} value=${text} onInput=${(e) => setText(e.target.value)}
        onKeyDown=${(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); send(); }
          if (e.key === "Escape") { setReplying(null); setText(""); }
        }}></textarea>
      <button class="sms-send" title=${t("sms_send")} disabled=${!text.trim()} onClick=${send}><${Icon} name="arrow-up" size=${16} stroke=${2.4} /></button>
    </div>`}
  </div>`;
}

/** One line for the settings row: where the update stands. */
function updateText() {
  const u = state.update;
  switch (u.state) {
    case "checking": return t("update_checking");
    case "up-to-date": return t("update_up_to_date");
    case "available": return t("update_available", u.version);
    case "downloading": return t("update_downloading", u.version);
    case "installing": return t("update_installing");
    case "failed": return u.reason;
    default: return t("update_version_now", state.version);
  }
}

// Which devices may use the mouse and keyboard of this PC: all of them until the person leaves one out.
function AllowedDevices({ s, patch }) {
  const people = state.devices.filter((d) => d.platform === "macos" || d.platform === "windows" || d.platform === "linux" || d.platform === "android");
  if (people.length === 0) return null;
  const listed = Array.isArray(s.pointerAllowed) ? s.pointerAllowed : null;
  const isOn = (d) => listed === null || listed.includes(d.id);
  const toggle = (d, on) => {
    const base = listed === null ? people.map((p) => p.id) : listed;
    patch({ pointerAllowed: on ? [...new Set([...base, d.id])] : base.filter((id) => id !== d.id) });
  };
  return html`<div style="display:flex;flex-direction:column;gap:8px">
    <div class="small muted">${t("mouse_who")}</div>
    <div class="card flush">
      ${people.map((d) => html`<${SettingRow} icon=${platformIcon(d.platform)} title=${d.name} sub=${d.online ? t("connected") : d.quiet ? t("inactive_word") : t("not_connected")} on=${isOn(d)} onChange=${(v) => toggle(d, v)} />`)}
    </div>
  </div>`;
}

// One mouse and keyboard for more computers, in the settings: how it works, where each computer sits, and who may use this PC.
function MouseSection({ s, patch }) {
  const others = state.devices.filter((d) => d.platform === "macos" || d.platform === "windows");
  const edges = ["left", "right", "top", "bottom"];
  const step = (icon, text) => html`<div style="display:flex;gap:12px;align-items:center"><span class="glyph" style="width:30px;height:30px;flex:none"><${Icon} name=${icon} size=${16} /></span><span>${text}</span></div>`;
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <div><h2>${t("mouse_title")}</h2><div class="muted">${t("mouse_intro")}</div></div>

    <div class="card" style="display:flex;flex-direction:column;gap:12px">
      <div style="font-weight:600">${t("mouse_how")}</div>
      ${step("devices", t("mouse_step1"))}
      ${step("pointer", t("mouse_step2"))}
      ${step("refresh", t("mouse_step3"))}
    </div>

    <h2>${t("mouse_here")}</h2>
    ${state.canShare
      ? html`<${ArrangementEditor} />
        <div class="card flush">
          <${SettingRow} icon="device-laptop" title=${t("side_auto")} sub=${t("side_auto_sub")} on=${s.sideCheck} onChange=${(v) => patch({ sideCheck: v })} />
          <${SettingRow} icon="volume" title=${t("side_sound")} sub=${t("side_sound_sub")}>
            <select value=${s.sideSound || "quiet"} onChange=${(e) => patch({ sideSound: e.target.value })}>
              <option value="quiet">${t("side_sound_quiet")}</option><option value="audible">${t("side_sound_audible")}</option>
            </select>
          <//>
          ${s.sideCheck && html`<${SettingRow} icon="refresh" title=${t("side_every")}>
            <select value=${String(s.sideCheckMinutes ?? 2)} onChange=${(e) => patch({ sideCheckMinutes: Number(e.target.value) })}>
              ${[1, 2, 5, 10].map((m) => html`<option value=${String(m)}>${m === 1 ? t("side_every_one") : t("side_every_n", m)}</option>`)}
              <option value="0">${t("side_every_never")}</option>
            </select>
          <//>`}
        </div>`
      : html`<div class="card"><div class="small muted">${t("share_pointer_linux")}</div></div>`}
    <div class="small muted">${t("mouse_other_must_allow")}</div>

    <h2>${t("mouse_in")}</h2>
    <div class="card flush">
      <${SettingRow} icon="pointer" title=${t("mouse_in_title")} sub=${t("mouse_in_sub")} on=${s.remoteInput && state.input.ok} grey=${!state.input.ok} onChange=${(v) => (v && !state.input.ok ? say(inputWhy()) : patch({ remoteInput: v }))} />
      ${state.hasLid && html`<${SettingRow} icon="device-laptop" title=${t("lid_title")} sub=${t("lid_sub")} on=${s.keepWhenLidClosed} onChange=${(v) => patch({ keepWhenLidClosed: v })} />`}
    </div>
    ${s.remoteInput && state.input.ok && html`<${AllowedDevices} s=${s} patch=${patch} />`}
    <div class="small muted">${t("mouse_firewall")}</div>

    <h2>${t("mouse_phone")}</h2>
    <div class="card"><div class="small muted">${t("mouse_phone_text")}</div></div>
  </div>`;
}

// Quick Share in the settings: the switch, and the devices that were found, to send files or the clipboard to.
function QuickShareSection({ s, patch }) {
  const [view, setView] = useState({ enabled: s.quickShare, peers: [], outgoing: [], problem: null });
  useEffect(() => {
    call("qs_state").then(setView).catch(() => {});
    let off;
    listen("quickshare", setView).then((f) => { off = f; });
    return () => off && off();
  }, []);
  const send = (peer, command) => call(command, { peer }).catch((e) => failed(e === "no-text" ? t("qs_no_text") : e));
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("qs_title")}</h2>
    <div class="card flush">
      <${SettingRow} icon="quickshare" title=${t("qs_title")} sub=${t("qs_sub")} on=${s.quickShare} onChange=${(v) => patch({ quickShare: v })} />
    </div>
    ${view.problem && html`<div class="small" style="color:var(--danger,#c0392b)">${view.problem}</div>`}
    ${s.quickShare && html`<h3 class="muted" style="margin:6px 0 0;font-size:13px">${t("qs_nearby")}</h3>
      ${view.peers.length === 0 ? html`<div class="card small muted">${t("qs_searching")}</div>` : html`<div class="card flush">
        ${view.peers.map((peer) => html`<${SettingRow} key=${peer.id} icon=${peer.kind === "phone" ? "device-mobile" : "device-laptop"} title=${peer.name} sub="">
          <div style="display:flex;gap:6px">
            <button class="btn small" onClick=${() => send(peer.id, "qs_pick_and_send")}>${t("qs_send_files")}</button>
            <button class="btn small" onClick=${() => send(peer.id, "qs_send_clipboard")}>${t("qs_send_clipboard")}</button>
          </div>
        <//>`)}
      </div>`}
      ${view.outgoing.map((o) => html`<div class="card small" key=${o.id}>${o.state === "sending" ? t("qs_sending_to", o.peerName) + (o.pin ? " \u00b7 " + t("qs_pin_is", o.pin) : "") : o.state === "sent" ? t("qs_sent_to", o.peerName) : o.state === "refused" ? t("qs_said_no", o.peerName) : t("qs_failed")}</div>`)}`}
  </div>`;
}

// AirPlay in the settings: the switch, the name in the menu of the sender, and what plays here now.
function AirPlaySection({ s, patch }) {
  const [view, setView] = useState({ enabled: s.airPlay, playing: null, problem: null });
  const [name, setName] = useState(s.airPlayName || "");
  useEffect(() => {
    call("airplay_state").then(setView).catch(() => {});
    let off;
    listen("airplay", setView).then((f) => { off = f; });
    return () => off && off();
  }, [s.airPlay]);
  const save = () => { if (name.trim() !== (s.airPlayName || "")) patch({ airPlayName: name }); };
  const playing = s.airPlay ? view.playing : null;
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>AirPlay</h2>
    <div class="card flush">
      <${SettingRow} icon="airplay" title=${t("ap_title")} sub=${t("ap_sub")} on=${s.airPlay} onChange=${(v) => patch({ airPlay: v })} />
      ${s.airPlay && html`<${SettingRow} icon="device-laptop" title=${t("ap_name")} sub="">
        <input type="text" maxlength="60" value=${name} placeholder=${state.self ? state.self.name : ""} aria-label=${t("ap_name")}
          onInput=${(e) => setName(e.target.value)} onBlur=${save} onKeyDown=${(e) => e.key === "Enter" && e.target.blur()} />
      <//>`}
      ${playing && html`<${SettingRow} icon="music" title=${t("ap_playing", playing.sender)} sub=${[playing.title, playing.artist].filter(Boolean).join(" \u00b7 ")}>
        <button class="btn small" onClick=${() => call("airplay_stop").catch(failed)}>${t("ap_stop")}</button>
      <//>`}
    </div>
    ${s.airPlay && view.problem && html`<div class="small" style="color:var(--danger,#c0392b)">${view.problem}</div>`}
  </div>`;
}

// The folders of this computer that other devices may look at, and what they may do there.
function FilesHostSection({ s, patch: patchSettings }) {
  const [policy, setPolicy] = useState(null);
  useEffect(() => { call("files_policy").then(setPolicy).catch(() => {}); }, []);
  const change = (patch) => call("files_update", { patch }).then(setPolicy).catch(failed);
  if (!policy) return null;
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("send_with_title")}</h2>
    <div class="card flush">
      <${SettingRow} icon="send" title=${t("send_with_title")} sub=${t("send_with_sub")} on=${s.fileManagerSend !== false}
        onChange=${(v) => patchSettings({ fileManagerSend: v })} />
    </div>
    <h2>${t("files_host_title")}</h2>
    <div class="card flush">
      <${SettingRow} icon="folder-open" title=${t("files_host_on")} sub=${t("files_host_on_sub")} on=${policy.enabled} onChange=${(v) => change({ enabled: v })} />
      ${policy.shares.map((share, index) => html`<${SettingRow} key=${share.path} icon="folder-open" title=${share.name} sub=${share.path}>
        <div style="display:flex;gap:10px;align-items:center">
          <label class="small muted" style="display:flex;gap:6px;align-items:center">${t("files_host_may_change")}
            <${Switch} on=${share.write} onChange=${(v) => change({ shareWrite: { index, write: v } })} label=${t("files_host_may_change")} /></label>
          <button class="btn small" onClick=${() => change({ removeShare: index })}>${t("remove")}</button>
        </div>
      <//>`)}
      <${SettingRow} icon="plus" title=${t("files_host_add")} sub="">
        <button class="btn small" onClick=${() => call("files_add_folder").then(setPolicy).catch(failed)}>${t("files_host_choose")}</button>
      <//>
      <${SettingRow} icon="trash" title=${t("files_host_delete")} sub=${t("files_host_delete_sub")} on=${policy.delete} onChange=${(v) => change({ delete: v })} disabled=${!policy.enabled} />
      <${SettingRow} icon="file" title=${t("files_host_hidden")} sub=${t("files_host_hidden_sub")} on=${policy.hidden} onChange=${(v) => change({ hidden: v })} disabled=${!policy.enabled} />
    </div>
  </div>`;
}

// The settings, in sections like the settings of the Mac: what belongs together is together, and a section is a page of its own.
// By subject, not by the part of the app that made them: what this computer does, what the phone brings here, what is shared,
// what is shown and steered, and what is heard.
const SECTIONS = [
  ["devices", "tab_devices", "users"], ["computer", "tab_computer", "device-desktop"], ["phone", "tab_phone", "device-mobile"], ["sharing", "tab_sharing", "send"], ["control", "tab_control", "pointer"],
  ["sound", "sound_media", "volume"], ["features", "tab_features", "circle-check"], ["about", "tab_about", "info-circle"],
];
// Where the sections of before went, for a place that still asks for one by its old name: the search of the desktop, a row on
// the page of a device, the tab that was open the last time.
const MOVED = { circle: "devices", general: "computer", clipboard: "sharing", files: "sharing", quickshare: "sharing", remote: "control", mouse: "control", health: "phone", updates: "about" };
const sectionFor = (id) => (MOVED[id] || id);

function rememberedSection() {
  try { const id = sectionFor(localStorage.getItem("settingsSection")); return SECTIONS.some(([known]) => known === id) ? id : "computer"; } catch { return "computer"; }
}

export function SettingsPage() {
  const s = state.settings;
  const [section, setSection] = useState(rememberedSection);
  const open = (id) => { setSection(id); try { localStorage.setItem("settingsSection", id); } catch { /* the choice is only a convenience */ } };
  // A section picked in the search of the desktop.
  const wanted = state.settingsWanted;
  useEffect(() => {
    if (!wanted) return;
    // Taken once, so opening Settings later starts where the person left it.
    state.settingsWanted = null;
    const id = sectionFor(wanted.section);
    if (!SECTIONS.some(([known]) => known === id)) return;
    open(id);
    // A subject holds more than one part now: the one that was asked for is brought into view.
    requestAnimationFrame(() => { const part = document.getElementById("set-" + wanted.section); if (part) part.scrollIntoView({ block: "start" }); });
  }, [wanted && wanted.at]);
  const patch = async (change) => { set({ settings: await call("set_settings", { patch: change }) }); setLanguage(state.settings.language, state.systemLanguage); };
  return html`<div class="wrap settings">
    <div><h1>${t("settings")}</h1></div>
    <div class="settings-body">
      <nav class="settings-nav" aria-label=${t("settings")}>
        ${SECTIONS.map(([id, label, icon]) => html`<button key=${id} class=${section === id ? "on" : ""} onClick=${() => open(id)}>
          <${Icon} name=${icon} size=${17} /><span>${t(label)}</span></button>`)}
      </nav>
      <div class="settings-content" key=${section}>
        ${section === "devices" && html`<${CircleSettings} />`}
        ${section === "computer" && html`<${GeneralSettings} s=${s} patch=${patch} part="computer" />`}
        ${section === "phone" && html`<div class="settings-stack"><${GeneralSettings} s=${s} patch=${patch} part="phone" /><div id="set-health"><${HealthSection} /></div></div>`}
        ${section === "sharing" && html`<div class="settings-stack"><${GeneralSettings} s=${s} patch=${patch} part="files" />
          <div id="set-files"><${FilesHostSection} s=${s} patch=${patch} /></div>
          <div id="set-quickshare"><${QuickShareSection} s=${s} patch=${patch} /></div>
          <div id="set-airplay"><${AirPlaySection} s=${s} patch=${patch} /></div>
          <div id="set-clipboard"><${ClipboardSettings} s=${s} patch=${patch} /></div></div>`}
        ${section === "control" && html`<div class="settings-stack"><div id="set-remote"><${RemoteSettings} s=${s} patch=${patch} /></div>
          <${GeneralSettings} s=${s} patch=${patch} part="camera" />
          <div id="set-mouse"><${MouseSection} s=${s} patch=${patch} /></div></div>`}
        ${section === "sound" && html`<${GeneralSettings} s=${s} patch=${patch} part="sound" />`}
        ${section === "features" && html`<${FeaturesSettings} />`}
        ${section === "about" && html`<div class="settings-stack"><div id="set-updates"><${UpdateSettings} s=${s} patch=${patch} /></div><${AboutSettings} /></div>`}
      </div>
    </div>
  </div>`;
}

// ---- What works --------------------------------------------------------------------------

/** What needs something first, then what works. */
const ordered = (features) => [...features.filter((f) => !f.ready), ...features.filter((f) => f.ready)];

/** Asks a device to open the page of its settings where a feature it is missing is turned on, and says where to look. */
const openOn = (device, page) => call("features_open_on", { id: device.id, page })
  .then(() => say(t(page.startsWith("switch:") ? "features_turned_on" : "features_opened", device.name)))
  .catch(() => say(t("features_unreachable", device.name)));

/** One feature: a tick when it works, or what is missing and a button to the place where it is turned on. */
function FeatureRow({ feature, action, enabled = true, open }) {
  return html`<div class="setting feature">
    <span class=${"feature-mark " + (feature.ready ? "ok" : "bad")}><${Icon} name=${feature.ready ? "circle-check" : "alert-triangle"} size=${18} /></span>
    <div class="grow"><div class="t">${feature.name}</div>${!feature.ready && feature.why && html`<div class="s">${feature.why}</div>`}</div>
    ${!feature.ready && feature.page && html`<button class="btn accent small" disabled=${!enabled} onClick=${() => open(feature.page)}>${feature.page.startsWith("switch:") ? t("features_turn_on") : action}</button>`}
  </div>`;
}

/** What works on each device and what does not, and why, with a button that opens the place where it is turned on. */
function FeaturesSettings() {
  const [mine, setMine] = useState([]);
  useEffect(() => {
    // Permissions and devices change outside the app, so this computer's own list is looked at again while the page is open.
    const load = () => call("features_local").then(setMine).catch(() => {});
    load();
    const timer = setInterval(load, 2000);
    return () => clearInterval(timer);
  }, []);
  const others = state.devices.filter((d) => !state.self || d.id !== state.self.id)
    .sort((a, b) => (a.online === b.online ? a.name.localeCompare(b.name) : a.online ? -1 : 1));
  const missing = mine.filter((f) => !f.ready).length + others.filter((d) => d.online).reduce((n, d) => n + (d.features || []).filter((f) => !f.ready).length, 0);
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("tab_features")}</h2>
    <div class="muted">${missing === 0 ? t("features_all_good") : t("features_missing", missing)}</div>
    <div class="card flush"><${SettingRow} icon="bulb" title=${t("tour_title")} sub=${t("tour_row_sub")}>
      <button class="btn small" onClick=${() => set({ page: "tour" })}>${t("tour_open")}</button><//></div>
    <h2>${state.self ? state.self.name : t("this_pc")}</h2>
    <div class="card flush">${ordered(mine).map((f) => html`<${FeatureRow} key=${f.id} feature=${f} action=${t("features_open_here")} open=${(page) => call("features_open_here", { page })} />`)}</div>
    ${others.map((d) => html`<div key=${d.id} style="display:flex;flex-direction:column;gap:6px">
      <h2 style="display:flex;align-items:center;gap:8px"><${Icon} name=${platformIcon(d.platform)} size=${16} />${d.name}${!d.online && html`<span class="small muted" style="font-weight:400">${t("features_offline_label")}</span>`}</h2>
      ${(d.features || []).length === 0
        ? html`<div class="card"><div class="small muted">${d.online ? t("features_old", d.name) : t("features_offline")}</div></div>`
        : html`<div class="card flush" style=${d.online ? "" : "opacity:.6"}>${ordered(d.features).map((f) => html`<${FeatureRow} key=${f.id} feature=${f}
            action=${t("features_open_on", d.name)} enabled=${d.online || d.ble} open=${(page) => openOn(d, page)} />`)}</div>`}
    </div>`)}
  </div>`;
}

// Focus the same on every device. On a desktop without a Do Not Disturb the switch is grey and off, and says why when pressed.
function FocusSettings({ s, patch }) {
  const [info, setInfo] = useState(null);
  useEffect(() => { call("focus_info").then(setInfo).catch(() => {}); }, []);
  if (!info) return null;
  const change = (v) => (v && !info.read ? say(t("focus_unsupported")) : patch({ focusShare: v }));
  return html`<h2>${t("focus")}</h2>
    <div class="card flush">
      <${SettingRow} icon="moon" title=${t("focus_share")} sub=${t(info.read && !info.set ? "focus_share_sub_send" : "focus_share_sub")} on=${info.read && (s.focusShare ?? true)} grey=${!info.read} onChange=${change} />
      ${info.read && info.set && html`<${SettingRow} icon="refresh" title=${t("focus_direction")} sub=${t("focus_direction_sub")}>
        <select value=${s.focusFollowOnly ? "follow" : "both"} onChange=${(e) => patch({ focusFollowOnly: e.target.value === "follow" })}>
          <option value="both">${t("focus_both")}</option><option value="follow">${t("focus_follow_only")}</option>
        </select>
      <//>`}
    </div>`;
}

/** The settings that were one long list under General, each now with the subject it belongs to: [part] says which of them. */
function GeneralSettings({ s, patch, part }) {
  const [name, setName] = useState(state.self ? state.self.name : "");
  const delays = ["low", "normal", "smooth"];
  const saved = (text) => say(text);
  if (part === "computer") return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("this_pc")}</h2>
    <div class="card" style="display:flex;gap:10px;align-items:center">
      <label class="muted" for="pcname">${t("pc_name")}</label>
      <input id="pcname" type="text" class="grow" value=${name} onInput=${(e) => setName(e.target.value)} />
      <button class="btn" disabled=${!name.trim() || (state.self && name === state.self.name)} onClick=${() => call("rename_self", { name: name.trim() }).then(() => set({ self: { ...state.self, name: name.trim() } })).catch(failed)}>${t("save")}</button>
    </div>
    <div class="small muted">${t("pc_name_sub")}</div>
    ${/* Set from here or from any other device; while it is off this row is the way back, without a banner. */ null}
    <div class="card flush">
      <${SettingRow} icon="power" title=${t("inactive_self_title")} sub=${state.self?.inactive ? t("inactive_self_sub_off") : t("inactive_sub_on")} on=${!state.self?.inactive}
        onChange=${(on) => state.self && call("set_inactive", { id: state.self.id, inactive: !on }).catch(failed)} />
    </div>

    <h2>${t("startup")}</h2>
    <div class="card flush">
      <${SettingRow} icon="power" title=${t("start_with_windows")} on=${state.autostart}
        onChange=${async (v) => { try { set({ autostart: await call("set_autostart", { enabled: v }) }); } catch (e) { failed(e); } }} />
      <${SettingRow} icon="x" title=${t("close_to_tray")} sub=${t("close_to_tray_sub")} on=${s.closeToTray} onChange=${(v) => patch({ closeToTray: v })} />
      <${SettingRow} icon="coffee" title=${t("keep_awake")} sub=${t("keep_awake_sub")} on=${s.keepAwake && state.canKeepAwake} grey=${!state.canKeepAwake}
        onChange=${(v) => (v && !state.canKeepAwake ? say(t("keep_awake_why")) : patch({ keepAwake: v }))} />
      ${(state.platform === "windows" || state.hasLid) && html`<${SettingRow} icon="device-laptop" title=${t("keep_awake_lid")}
        on=${s.keepAwakeLid !== false} disabled=${!s.keepAwake || !state.canKeepAwake} onChange=${(v) => patch({ keepAwakeLid: v })} />`}
    </div>

    <h2>${t("connection")}</h2>
    <div class="card flush">
      <${SettingRow} icon="wifi" title=${t("auto_tailscale")} sub=${t("auto_tailscale_sub")} on=${s.autoTailscale} onChange=${(v) => patch({ autoTailscale: v })} />
      ${state.canBluetooth && html`<${SettingRow} icon="bluetooth" title=${t("ble_messages")} sub=${t("ble_messages_sub")} on=${s.bleMessages !== false} onChange=${(v) => patch({ bleMessages: v })} />`}
    </div>

    ${state.platform === "linux" && html`<${SearchSettings} s=${s} patch=${patch} />`}

    <h2>${t("language")}</h2>
    <div class="card flush">
      <${SettingRow} icon="info-circle" title=${t("language")}>
        <select value=${s.language} onChange=${(e) => patch({ language: e.target.value })}>
          <option value="auto">${t("language_auto")}</option><option value="en">English</option><option value="nl">Nederlands</option>
        </select>
      <//>
    </div>

    <h2>${t("backup")}</h2>
    <div class="card flush">
      <${SettingRow} icon="upload" title=${t("backup_export")} sub=${t("backup_sub")}>
        <button class="btn small" onClick=${() => call("settings_export").then((done) => done && saved(done.missing.length ? t("backup_saved_without", done.missing.join(", ")) : t("backup_saved"))).catch(failed)}>${t("backup_export_button")}</button>
      <//>
      <${SettingRow} icon="download" title=${t("backup_import")} sub=${t("backup_import_sub")}>
        <button class="btn small" onClick=${() => call("settings_import").then((opened) => opened && set({ dialog: { kind: "restore", ...opened } })).catch(failed)}>${t("backup_import_button")}</button>
      <//>
    </div>
  </div>`;
  if (part === "phone") return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("tab_phone")}</h2>
    <div class="card flush">
      <${SettingRow} icon="bell" title=${t("phone_notifications")} on=${s.phoneNotifications} onChange=${(v) => patch({ phoneNotifications: v })} />
      <${SettingRow} icon="clipboard" title=${t("copy_codes")} on=${s.copyCodes} onChange=${(v) => patch({ copyCodes: v })} />
      <${SettingRow} icon="bolt" title=${t("battery_alerts")} sub=${t("battery_alerts_sub")} on=${s.batteryAlerts} onChange=${(v) => patch({ batteryAlerts: v })} />
      <${SettingRow} icon="phone" title=${t("pause_during_calls")} on=${s.pauseDuringCalls} onChange=${(v) => patch({ pauseDuringCalls: v })} />
      <${SettingRow} icon="key" title=${t("unlock_afar")} sub=${t("unlock_afar_sub")} on=${s.unlockFromAfar && state.canUnlock} grey=${!state.canUnlock}
        onChange=${(v) => (v && !state.canUnlock ? say(t("unlock_afar_why")) : patch({ unlockFromAfar: v }))} />
    </div>

    <${FocusSettings} s=${s} patch=${patch} />
  </div>`;
  if (part === "sound") return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("sound_media")}</h2>
    <div class="card flush">
      <${SettingRow} icon="music" title=${t("system_media")} sub=${t("system_media_sub")} on=${s.systemMedia} onChange=${(v) => patch({ systemMedia: v })} />
      <${SettingRow} icon="music" title=${t("share_media")} sub=${t("share_media_sub")} on=${s.shareMedia} onChange=${(v) => patch({ shareMedia: v })} />
      <${SettingRow} icon="volume" title=${t("phone_sound")} sub=${t("phone_sound_sub")} on=${s.phoneSound} onChange=${(v) => patch({ phoneSound: v })} />
      <${SettingRow} icon="hourglass" title=${t("sound_delay")} sub=${t("sound_delay_sub")} disabled=${!s.phoneSound}>
        <select value=${s.soundDelay || "normal"} disabled=${!s.phoneSound} onChange=${(e) => patch({ soundDelay: e.target.value })}>
          ${delays.map((d) => html`<option value=${d}>${t("delay_" + d)}</option>`)}
        </select>
      <//>
      <${FindSoundRow} SettingRow=${SettingRow} />
    </div>
  </div>`;
  if (part === "files") return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("received_files")}</h2>
    <div class="card flush">
      <${SettingRow} icon="download" title=${t("download_folder")} sub=${state.downloadDir}>
        <div style="display:flex;gap:6px">
          <button class="btn small" onClick=${async () => { const dir = await call("choose_download_dir"); if (dir) set({ downloadDir: dir }); }}>${t("change")}</button>
          <button class="btn small" onClick=${() => call("open_downloads").catch(failed)}>${t("open_folder")}</button>
        </div>
      <//>
    </div>
  </div>`;
  // The camera of a phone for OBS: it is about what this computer shows, so it sits with the screen.
  return html`<div class="card flush">
      <${SettingRow} icon="camera" title=${html`${t("camera_obs")} <span class="muted" title=${t("camera_obs_info", OBS_ADDRESS)} style="cursor:help">ⓘ</span>`} on=${s.cameraToObs} onChange=${(v) => patch({ cameraToObs: v })}>
        <div style="display:flex;gap:8px;align-items:center">
          ${s.cameraToObs && html`<button class="btn small" title=${OBS_ADDRESS} onClick=${() => navigator.clipboard.writeText(OBS_ADDRESS).then(() => say(t("camera_obs_copied"))).catch(failed)}>${t("copy_address")}</button>`}
          <${Switch} on=${s.cameraToObs} onChange=${(v) => patch({ cameraToObs: v })} label=${t("camera_obs")} />
        </div>
      <//>
  </div>`;
}

// What the search of GNOME and KRunner finds of Tandem, a switch per kind. Messages and the clipboard are off until they are turned on.
function SearchSettings({ s, patch }) {
  const rows = [["searchDevices", "devices", "search_devices", true], ["searchActions", "bolt", "search_actions", true],
    ["searchMessages", "message", "search_messages", false], ["searchClipboard", "clipboard", "search_clipboard", false],
    ["searchFiles", "files", "search_files", true], ["searchSettings", "settings", "search_settings", true]];
  return html`<h2>${t("search_title")}</h2>
    <div class="card flush">
      <${SettingRow} icon="phone" title=${t("contacts_search")} sub=${t("contacts_search_sub")} on=${s.contactsSearch !== false} onChange=${(v) => patch({ contactsSearch: v })} />
      ${rows.map(([key, icon, label, byDefault]) => html`<${SettingRow} key=${key} icon=${icon} title=${t(label)} sub=${t(label + "_sub")}
        on=${byDefault ? s[key] !== false : s[key] === true} onChange=${(v) => patch({ [key]: v })} />`)}
    </div>
    <div class="small muted">${t("search_note")}</div>`;
}

// What is kept of what was copied, for how long, and a way to empty it.
function ClipboardSettings({ s, patch }) {
  const [info, setInfo] = useState({ count: 0, pinned: 0, bytes: 0 });
  const load = () => call("clip_history_info").then(setInfo).catch(() => {});
  useEffect(() => { load(); let off; listen("clip-history", load).then((f) => { off = f; }); return () => off && off(); }, []);
  const choose = (value, list, change, label) => html`<select value=${value} onChange=${(e) => change(Number(e.target.value))}>
    ${list.map((v) => html`<option value=${v}>${label(v)}</option>`)}</select>`;
  const summary = [t("clip_items", info.count), info.pinned ? t("clip_pinned", info.pinned) : "", info.bytes ? fmtSize(info.bytes) : ""].filter(Boolean).join(", ");
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("tab_clipboard")}</h2>
    <div class="card flush">
      <${SettingRow} icon="photo" title=${t("clip_screenshots")} sub=${t("clip_screenshots_sub")} on=${s.sendScreenshots !== false} onChange=${(v) => patch({ sendScreenshots: v })} />
    </div>
    <h2>${t("clip_history_heading")}</h2>
    <div class="card flush">
      <${SettingRow} icon="clipboard" title=${t("clip_keep")} sub=${t("clip_keep_sub")} on=${s.clipHistory} onChange=${(v) => patch({ clipHistory: v })} />
    </div>
    <div class="small muted">${t("clip_secret_note")}</div>
    <h2>${t("clip_what_kept")}</h2>
    <div class="card flush">
      <${SettingRow} icon="files" title=${t("clip_limit")} disabled=${!s.clipHistory}>
        ${choose(s.clipLimit || 250, [100, 250, 500, 1000], (v) => patch({ clipLimit: v }), (v) => String(v))}
      <//>
      <${SettingRow} icon="hourglass" title=${t("clip_days")} disabled=${!s.clipHistory}>
        ${choose(s.clipDays || 30, [7, 30, 90, 365], (v) => patch({ clipDays: v }), (v) => t("days_" + v))}
      <//>
      <${SettingRow} icon="trash" title=${t("clip_saved")} sub=${summary || t("nothing_yet")}>
        <button class="btn small danger" disabled=${!info.count} onClick=${() => { if (confirm(t("clip_clear_confirm"))) call("clip_history_clear", { keepPinned: false }).then(load).catch(failed); }}>${t("clip_clear")}</button>
      <//>
    </div>
    <div class="small muted">${t("clip_pinned_note")}</div>
  </div>`;
}

// This computer as a screen that other devices can look at and use, who may, and what the desktop was asked.
function RemoteSettings({ s, patch }) {
  const [access, setAccess] = useState(null);
  const load = () => call("access_status").then(setAccess).catch(() => {});
  useEffect(() => { load(); }, []);
  const people = state.devices.filter((d) => d.platform === "macos" || d.platform === "windows" || d.platform === "linux" || d.platform === "android");
  const forget = () => call("portal_forget").then(() => { load(); say(t("access_forgotten")); }).catch(failed);
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("tab_remote")}</h2>
    <div class="muted">${t("remote_intro")}</div>
    <div class="card flush">
      <${SettingRow} icon="device-desktop" title=${t("remote_host")} sub=${t("remote_host_sub")} on=${s.screenHost && state.canHost} grey=${!state.canHost}
        onChange=${(v) => (v && !state.canHost ? say(t("remote_unavailable")) : patch({ screenHost: v }))} />
    </div>
    <h2>${t("screen_sound")}</h2>
    <div class="card flush">
      <${SettingRow} icon="volume" title=${t("screen_sound_where")} sub=${t("screen_sound_where_sub")}>
        <select value=${s.screenSound || "there"} onChange=${(e) => patch({ screenSound: e.target.value })}>
          <option value="there">${t("screen_sound_there")}</option><option value="here">${t("screen_sound_here")}</option>
        </select>
      <//>
      <${SettingRow} icon="volume" title=${t("screen_sound_ask")} sub=${t("screen_sound_ask_sub")} on=${s.screenSoundAsk !== false}
        disabled=${s.screenSound === "here"} onChange=${(v) => patch({ screenSoundAsk: v })} />
      ${Object.keys(s.screenSoundDevices || {}).length > 0 && html`<${SettingRow} icon="volume" title=${t("screen_sound_forget")}>
        <button class="btn" onClick=${() => patch({ screenSoundForget: true })}>${t("screen_sound_forget_button")}</button>
      <//>`}
    </div>
    ${state.canHost && html`<h2>${t("remote_per_device")}</h2>`}
    ${!state.canHost ? null : people.length === 0
      ? html`<div class="card"><div class="small muted">${t("remote_none")}</div></div>`
      : people.map((d) => html`<${PolicyBlock} key=${d.id} device=${d} />`)}
    ${access && access.wayland && html`<h2>${t("access_title")}</h2>
      <div class="card flush">
        <${SettingRow} icon="pointer" title=${t("access_input")} sub=${access.inputAllowed ? "" : t("access_not_yet")}>
          <span class=${"chip " + (access.inputAllowed ? "ok" : "")}>${access.inputAllowed ? t("access_yes") : t("access_no")}</span>
        <//>
        <${SettingRow} icon="device-desktop" title=${t("access_screen")} sub=${access.screenAllowed ? "" : t("access_not_yet")}>
          <span class=${"chip " + (access.screenAllowed ? "ok" : "")}>${access.screenAllowed ? t("access_yes") : t("access_no")}</span>
        <//>
        <${SettingRow} icon="x" title=${t("access_forget")} sub=${t("access_forget_sub")}>
          <button class="btn small" disabled=${!access.inputAllowed && !access.screenAllowed} onClick=${forget}>${t("access_forget_button")}</button>
        <//>
      </div>
      <div class="small muted">${t("access_wayland_note")}</div>`}
  </div>`;
}

// Looking for a newer Tandem, and what changed in the versions that came out.
function healthShown() {
  try { return localStorage.getItem("healthShown") === "1"; } catch { return false; }
}

/**
 * What is set for the watch's measuring, as under the health page on the phone: waking gently, the heart rate all day and the step goal.
 * Kept on the phone that has the watch, which passes it on.
 */
function HealthChoices() {
  const device = (state.devices || []).find((d) => d.id === watchPhoneId(state.devices) && d.status.watch.settings);
  const [wanted, setWanted] = useState({});
  const settings = device && device.status.watch.settings;
  useEffect(() => setWanted({}), [JSON.stringify(settings)]);
  if (!device) return null;
  const shown = { ...settings, ...wanted };
  const why = device.online ? "" : t("watch_phone_away");
  const change = (patch) => {
    setWanted((before) => ({ ...before, ...patch }));
    call("set_watch_settings", { id: device.id, ...patch }).catch(failed);
  };
  const toggle = (icon, key, title, sub) => html`<${SettingRow} icon=${icon} title=${t(title)} sub=${t(sub)} why=${why}>
    <${Switch} on=${shown[key]} label=${t(title)} disabled=${!device.online} onChange=${(on) => change({ [key]: on })} />
  <//>`;
  // The strength only while waking gently is on, and only from a phone that knows it: an older one sends nothing or 0.
  const strength = shown.smartWake && shown.wakeStrength > 0;
  return html`<h2>${t("health_prefs")}</h2>
    <div class="card flush">
      ${toggle("alarm", "smartWake", "watch_wake", "watch_wake_sub")}
      ${strength && html`<${SettingRow} icon="vibrate" title=${t("watch_wake_strength")} sub=${t("watch_wake_strength_sub", shown.wakeStrength)} why=${why}>
        <input type="range" class="wake-strength" min="10" max="100" step="10" value=${shown.wakeStrength} disabled=${!device.online}
          aria-label=${t("watch_wake_strength")} onChange=${(e) => change({ wakeStrength: Number(e.currentTarget.value) })} />
      <//>`}
      ${toggle("heart", "heartAllDay", "watch_heart", "watch_heart_sub")}
      <${SettingRow} icon="walk" title=${t("watch_goal")} sub=${t("watch_goal_row", shown.stepGoal.toLocaleString(language() === "nl" ? "nl" : "en"))} why=${why}>
        <button class="btn small" disabled=${!device.online} onClick=${() => set({ dialog: { kind: "step-goal", id: device.id, goal: shown.stepGoal } })}>${t("change")}</button>
      <//>
    </div>`;
}

/** Health as a page of the main window, opened from the page of the watch: the overview, a page per part, and the settings behind the gear. */
export function HealthPage() {
  // In a plain browser a part can be asked for by name (`?part=heart`), as `?page=` does for pages.
  // A tile on the page of the watch opens its own part (`healthPart`), and back from it goes to the watch, where the tile was.
  const [direct] = useState(() => state.healthPart || null);
  useEffect(() => { if (state.healthPart) set({ healthPart: null }); }, []);
  const [part, setPart] = useState(() => direct || (native ? null : new URLSearchParams(location.search).get("part")));
  const titles = { sleep: "health_sleep", activity: "health_activity_title", heart: "health_heart_title", settings: "health_settings_title" };
  const back = () => (part && part !== direct ? setPart(null) : set({ page: "watch" }));
  return html`<div class="wrap">
    <div class="card" style="--tint:var(--accent-soft);background-image:linear-gradient(var(--accent-soft),var(--accent-soft))">
      <div class="head">
        <button class="iconbtn" title=${t(part ? "back" : "back_to_watch")} aria-label=${t(part ? "back" : "back_to_watch")} onClick=${back}><${Icon} name="chevron-left" size=${18} /></button>
        <span class="health-entry-icon"><${Icon} name="heart" size=${20} /></span>
        <div class="info grow">
          <div class="title">${t(part ? titles[part] : "tab_health")}</div>
          ${!part && html`<div class="small muted">${t("health_open_sub")}</div>`}
        </div>
        ${part !== "settings" && html`<button class="iconbtn" title=${t("health_settings_title")} aria-label=${t("health_settings_title")} onClick=${() => setPart("settings")}><${Icon} name="settings" size=${18} /></button>`}
      </div>
    </div>
    <${HealthSection} plain=${true} part=${part} onOpen=${setPart} />
  </div>`;
}

function HealthSection({ plain = false, part = null, onOpen = () => {} } = {}) {
  const [shown, setShown] = useState(healthShown);
  const [insights, setInsights] = useState(null);
  useEffect(() => {
    call("health_insights", { offset: -new Date().getTimezoneOffset() }).then(setInsights).catch(() => setInsights(null));
  }, [state.health]);
  const hasWatch = (state.devices || []).some((d) => d.status?.watch?.paired);
  const records = (state.health || []).filter((r) => r.kind === "sleep" || r.kind === "workout").slice(0, 60);
  const goal = ((state.devices || []).find((d) => d.status?.watch?.settings) || {}).status?.watch?.settings?.stepGoal;
  const watchDevice = (state.devices || []).find((d) => d.id === state.selected && d.status?.watch?.paired);
  const visible = hasWatch || shown;
  // The page opens on the overview with a page per part; the choices and your data are behind the gear, and they are what Settings
  // shows for Health.
  const settings = !plain || part === "settings";
  const change = (on) => {
    setShown(on);
    try { localStorage.setItem("healthShown", on ? "1" : "0"); } catch { /* the choice only lasts until this window closes */ }
  };
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    ${!plain && html`<h2>${t("tab_health")}</h2>`}
    ${!hasWatch && (settings || !shown) && html`<div class="card flush"><${SettingRow} icon="moon" title=${t("health_show")} sub=${t("health_show_sub")} on=${shown} onChange=${change} /></div>`}
    ${!settings && visible && insights && part == null && html`<${HealthOverview} i=${insights} records=${records} goal=${goal} onOpen=${onOpen} />`}
    ${!settings && visible && insights && part === "sleep" && html`<${SleepDetail} i=${insights} records=${records} />`}
    ${!settings && visible && insights && part === "activity" && html`<${ActivityDetail} i=${insights} records=${records} goal=${goal} />`}
    ${!settings && visible && insights && part === "heart" && html`<${HeartDetail} i=${insights} phone=${watchDevice && watchDevice.id} live=${!!(watchDevice && watchDevice.online && watchDevice.status?.watch?.online)} />`}
    ${!settings && visible && records.length === 0 && html`<div class="muted">${t("health_empty", ((state.devices || []).find((d) => d.status?.watch?.paired) || {}).name || t("your_phone"))}</div>`}
    ${settings && html`<${HealthChoices} />`}
    ${settings && visible && records.length > 0 && html`<div class="card flush"><${SettingRow} icon="download" title=${t("health_export")} sub=${t("health_export_sub")}>
      <button onClick=${() => call("health_export", { offset: -new Date().getTimezoneOffset() }).then((path) => path && say(t("health_saved"))).catch((e) => say(String(e)))}>${t("health_export")}</button>
    <//></div>`}
  </div>`;
}

function UpdateSettings({ s, patch }) {
  const [news, setNews] = useState([]);
  useEffect(() => { call("whats_new").then(setNews).catch(() => {}); }, []);
  const lang = language() === "nl" ? "nl" : "en";
  const busy = ["checking", "downloading", "installing"].includes(state.update.state);
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("tab_updates")}</h2>
    <div class="card flush">
      <${SettingRow} icon="refresh" title=${t("auto_update")} sub=${t("auto_update_sub")} on=${s.autoUpdate} onChange=${(v) => patch({ autoUpdate: v })} />
      <${SettingRow} icon="arrow-down" title=${t("check_now")} sub=${updateText()}>
        <button class="btn small" disabled=${busy} onClick=${() => call("check_update").then((u) => set({ update: { dismissed: state.update.dismissed, ...u } })).catch(failed)}>${t("check_now")}</button>
      <//>
    </div>
    <h2>${t("whats_new")}</h2>
    ${news.length === 0
      ? html`<div class="card"><div class="small muted">${t("nothing_yet")}</div></div>`
      : news.map((entry) => { const text = entry[lang] || entry.en; return html`<div key=${entry.version} class="card" style="display:flex;flex-direction:column;gap:6px">
          <div style="display:flex;gap:8px;align-items:baseline"><b>${text.title}</b><span class="small muted">${entry.version}</span><span class="grow"></span><span class="small faint">${entry.date}</span></div>
          <ul style="margin:0;padding-left:18px">${(text.new || []).map((line) => html`<li>${line}</li>`)}</ul>
        </div>`; })}
  </div>`;
}

function AboutSettings() {
  return html`<div style="display:flex;flex-direction:column;gap:12px">
    <h2>${t("about")}</h2>
    <div class="card">
      <div>Tandem ${state.version}${state.build ? " (" + state.build + ")" : ""}</div>
      <div class="small muted" style="margin-top:6px">${t("experimental_note")}</div>
      <div class="small muted" style="margin-top:6px">${t("firewall")}</div>
      <div style="margin-top:10px;display:flex;gap:8px"><button class="btn small" onClick=${() => call("open_logs").catch(failed)}>${t("open_logs")}</button><button class="btn small" onClick=${() => call("open_traffic").catch(failed)}>${t("open_traffic")}</button></div>
    </div>
  </div>`;
}

export { language };
