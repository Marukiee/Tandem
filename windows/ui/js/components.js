// Pieces both windows use.
import { html, useEffect, useRef, useState } from "../vendor/preact-htm.js";
import { call } from "./backend.js";
import { Icon } from "./icons.js";
import { t } from "./i18n.js";
import { state } from "./store.js";

/**
 * The phone whose watch is shown. A watch talks to one phone at a time, but the phone it left still says it has one, only not
 * connected: so the phone it is with now, else a phone that is connected, else the first that has one.
 */
export function watchPhoneId(devices) {
  const holders = (devices || []).filter((d) => d.status && d.status.watch && d.status.watch.paired);
  const pick = holders.find((d) => d.online && d.status.watch.online) || holders.find((d) => d.online) || holders[0];
  return pick ? pick.id : null;
}

export const platformIcon = (platform) =>
  ({ android: "device-mobile", ios: "device-mobile", macos: "device-laptop", windows: "device-desktop", linux: "device-desktop", watch: "device-watch" })[platform] || "devices";

export function fmtSize(bytes) {
  if (!bytes) return "0 KB";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let n = bytes;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return (n >= 100 || i === 0 ? Math.round(n) : n.toFixed(1)).toString().replace(".", ",") + " " + units[i];
}

export function fmtTime(ms) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600), m = Math.floor(total / 60) % 60, s = total % 60;
  return (h ? h + ":" + String(m).padStart(2, "0") : m) + ":" + String(s).padStart(2, "0");
}

export function ago(ts) {
  const diff = Math.max(0, Date.now() - ts);
  const m = Math.floor(diff / 60000);
  const rtf = new Intl.RelativeTimeFormat(document.documentElement.lang, { numeric: "auto" });
  if (m < 1) return rtf.format(0, "minute");
  if (m < 60) return rtf.format(-m, "minute");
  if (m < 1440) return rtf.format(-Math.floor(m / 60), "hour");
  return rtf.format(-Math.floor(m / 1440), "day");
}

export function DeviceGlyph({ device, size = 40, ring = false }) {
  // With a ring, the disc leaves room for it and a gap.
  const inner = ring ? size - 10 : size;
  const glyph = html`<span class=${"glyph" + (device.online ? " on" : "")} style=${`width:${inner}px;height:${inner}px`}>
    <${Icon} name=${platformIcon(device.platform)} size=${Math.round(inner * 0.5)} />
  </span>`;
  if (!ring) return glyph;
  // The battery as a ring around the device: the same circle in the wide sidebar and in the narrow one. In the main colour, as on
  // the Mac; green only while it charges, red when it is nearly empty.
  const battery = device.online && device.status && device.status.battery;
  const tone = !battery ? " none" : battery.charging ? " charging" : battery.level <= 15 ? " low" : "";
  return html`<span class=${"ringed" + tone} style=${`width:${size}px;height:${size}px;--level:${battery ? battery.level : 0}`}>${glyph}</span>`;
}

/** The device drawn as what it is, at the head of its page: a phone, a laptop, a screen on a foot or a watch. */
export function DeviceArt({ device }) {
  const kind = { "device-mobile": "phone", "device-laptop": "laptop", "device-watch": "watch" }[platformIcon(device.platform)] || "desktop";
  const shape = {
    // A round watch on its strap, the face in the same colours as the others.
    watch: html`<path d="M22 18.7 24 9h16l2 9.7M22 53.3l2 9.7h16l2-9.7" class="line" /><circle cx="32" cy="36" r="20" class="body" /><rect x="53.5" y="31.5" width="4" height="9" rx="2" class="dot" />`,
    phone: html`<rect x="13" y="2" width="38" height="68" rx="9" class="body" /><circle cx="32" cy="9.5" r="1.8" class="dot" />`,
    laptop: html`<rect x="9" y="12" width="46" height="34" rx="5" class="body" /><path d="M3 54h58" class="line" />`,
    desktop: html`<rect x="5" y="9" width="54" height="38" rx="5" class="body" /><path d="M32 47v10M21 59h22" class="line" />`,
  }[kind];
  return html`<svg class=${"devart" + (device.online ? " on" : "")} viewBox="0 0 64 72" width="64" height="72" aria-hidden="true">
    <defs><linearGradient id=${"devart-" + kind} x1="0" y1="0" x2="1" y2="1"><stop offset="0" class="from" /><stop offset="1" class="to" /></linearGradient></defs>
    <g style=${`--fill:url(#devart-${kind})`}>${shape}</g>
  </svg>`;
}

// One menu at a time: opening the next closes the one that was open.
let closeOpenMenu = null;

/** The three dots of a row: everything that can be done with it, in one menu. An item is { icon, label, run, danger }. */
export function RowMenu({ items, label }) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!open) return undefined;
    const shut = () => setOpen(false);
    const key = (e) => { if (e.key === "Escape") shut(); };
    if (closeOpenMenu) closeOpenMenu();
    closeOpenMenu = shut;
    // Closed by a press anywhere else; the press on the dots themselves is dealt with by the button.
    setTimeout(() => document.addEventListener("click", shut), 0);
    document.addEventListener("keydown", key);
    return () => { document.removeEventListener("click", shut); document.removeEventListener("keydown", key); if (closeOpenMenu === shut) closeOpenMenu = null; };
  }, [open]);
  const shown = items.filter(Boolean);
  if (!shown.length) return null;
  return html`<span class="menuwrap" onClick=${(e) => e.stopPropagation()} onMouseDown=${(e) => e.stopPropagation()}>
    <button class=${"ib" + (open ? " open" : "")} title=${label} aria-label=${label} aria-haspopup="menu" aria-expanded=${open} onClick=${() => setOpen(!open)}><${Icon} name="dots" size=${18} /></button>
    ${open && html`<div class="rowmenu" role="menu">
      ${shown.map((it) => html`<button role="menuitem" class=${"menuitem" + (it.danger ? " danger" : "")} onClick=${() => { setOpen(false); it.run(); }}>
        <${Icon} name=${it.icon} size=${16} /><span>${it.label}</span></button>`)}
    </div>`}
  </span>`;
}

/** A number that runs to its new value instead of jumping, so a battery that charges up or drains reads as moving. */
function useCountUp(target, ms = 520) {
  const [shown, setShown] = useState(target);
  const from = useRef(target);
  useEffect(() => {
    const start = performance.now();
    const begin = from.current;
    let frame = 0;
    const tick = (now) => {
      const t = Math.min(1, (now - start) / ms);
      // Fast at first and then settling, the way the rest of the interface moves.
      const eased = 1 - Math.pow(1 - t, 3);
      const value = Math.round(begin + (target - begin) * eased);
      from.current = value;
      setShown(value);
      if (t < 1) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [target]);
  return shown;
}

/** The battery as a ring. The arc only closes at 100, and a bolt (not a word) says it is charging. Everything that changes moves: the arc
 *  runs, the colour fades, the number counts, and the bolt grows in (or out) and takes the number with it. */
export function BatteryRing({ battery, size = 66, connected = true }) {
  const level = battery.level;
  const stroke = size * 0.11;
  const r = (size - stroke) / 2;
  const c = 2 * Math.PI * r;
  const arc = level >= 100 ? 1 : (level / 100) * 0.945;
  const colour = !connected ? "var(--text-3)" : battery.charging ? "var(--ok)" : level <= 15 ? "var(--bad)" : "var(--accent)";
  const shown = useCountUp(level);
  return html`<div class="ring" style=${`width:${size}px;height:${size}px`} title=${t("battery") + " " + level + "%"}>
    <svg width=${size} height=${size}>
      <circle cx=${size / 2} cy=${size / 2} r=${r} fill="none" stroke="var(--line-strong)" stroke-width=${stroke} />
      <circle cx=${size / 2} cy=${size / 2} r=${r} fill="none" stroke=${colour} stroke-width=${stroke} stroke-linecap="round"
        stroke-dasharray=${`${c * arc} ${c}`} style="transition: stroke-dasharray 0.8s cubic-bezier(0.2, 0.9, 0.3, 1), stroke 0.45s ease" />
    </svg>
    <div class="mid">
      <span class="num" style=${`font-size:${size * 0.29}px`}>${shown}</span>
      <span class=${"bolt-wrap" + (battery.charging && connected ? " on" : "")} style=${`--h:${size * 0.2}px`}>
        <${Icon} name="bolt" size=${size * 0.2} class="bolt" filled=${true} stroke=${1.5} />
      </span>
    </div>
  </div>`;
}

export function Chip({ icon, children, tone = "" }) {
  return html`<span class=${"chip " + tone}>${icon && html`<${Icon} name=${icon} size=${14} />`}${children}</span>`;
}

// `grey`: looks off and greyed but still takes a press, so the page can say why it cannot be on. A disabled button would take none.
export function Switch({ on, onChange, label, disabled, grey }) {
  return html`<button class=${"switch" + (on && !grey ? " on" : "") + (grey ? " grey" : "")} role="switch" aria-checked=${on && !grey} aria-disabled=${!!grey} aria-label=${label}
    disabled=${!!disabled} onClick=${() => !disabled && onChange(grey ? true : !on)}></button>`;
}

const routeText = { lan: "local_network", tailnet: "tailscale", other: "internet" };

/** What is known of how this device is connected, as small labels under its name. */
export function deviceChips(d) {
  const chips = [];
  // Reached over Bluetooth only: blue and not grey, so it reads as a link that is there, and which one.
  chips.push(d.online
    ? html`<${Chip} icon="circle-check" tone="ok">${t("connected")}<//>`
    : d.quiet
      ? html`<${Chip} icon="power">${t("inactive_word")}<//>`
    : d.ble
      ? html`<${Chip} icon="bluetooth" tone="accent">${t("over_bluetooth")}<//>`
      : html`<${Chip} icon="cloud-off">${t("not_connected")}<//>`);
  if (!d.online) return chips;
  if (d.route) chips.push(html`<${Chip} icon=${d.route === "lan" ? "wifi" : "link"}>${t(routeText[d.route])}<//>`);
  if (d.rttMs != null) chips.push(html`<${Chip}>${d.rttMs} ms<//>`);
  const net = d.status && d.status.network;
  const hotspot = d.status && d.status.hotspot === true;
  if (net && hotspot && net.kind === "cellular") {
    chips.push(html`<${Chip} icon="antenna-bars-5" tone="accent">${t("hotspot_cellular")}<//>`);
  } else {
    // A computer says no network of its own, but where it was last seen: the network it is on now, as a chip with the others.
    const seenOn = !net && d.lastSeen && d.lastSeen.ssid;
    if (seenOn) chips.push(html`<${Chip} icon="wifi">${d.lastSeen.ssid}<//>`);
    if (net) {
      const text = { wifi: net.ssid ? t("on_wifi_ssid", net.ssid) : t("on_wifi"), cellular: net.roaming ? t("on_cellular_roaming") : t("on_cellular"), ethernet: t("on_ethernet"), none: t("no_network"), other: t("no_network") }[net.kind];
      chips.push(html`<${Chip} icon=${net.kind === "cellular" ? "antenna-bars-5" : "wifi"}>${text}<//>`);
    }
    if (hotspot) chips.push(html`<${Chip} icon="antenna-bars-5" tone="accent">${t("hotspot_on")}<//>`);
  }
  // A phone says it on its button.
  if (d.status && d.status.dnd && d.status.sound == null) chips.push(html`<${Chip} icon="moon">${t("dnd")}<//>`);
  return chips;
}

/**
 * The players of a device at the bottom of its header card. The box is always there, at no height while nothing plays,
 * so a start opens it and a stop closes it with the same transition. While it closes it keeps what it showed last, so
 * the player fades out whole instead of emptying first, and lets go of it once it is shut.
 */
export function HeadPlayers({ device, players }) {
  const live = players.length > 0;
  const last = useRef(players);
  const [, cleared] = useState(0);
  if (live) last.current = players;
  const shown = live ? players : last.current;
  const shut = (e) => {
    // Only the box itself: the cover and the bar inside it have transitions of their own that bubble up to here.
    if (live || e.target !== e.currentTarget || e.propertyName !== "grid-template-rows") return;
    last.current = [];
    cleared((n) => n + 1);
  };
  return html`<div class=${"head-players" + (live ? " open" : "")} onTransitionEnd=${shut}>
    <div class="in" inert=${!live}><div class="list">
      ${shown.map((p) => html`<${PlayerCard} key=${p.id} device=${device} player=${p} />`)}
    </div></div>
  </div>`;
}

/** What plays on a device, on a card of its own under its head. With more than one player there is a tab per app, and the one
    that plays has a speaker beside its name. It opens and closes the way the players in the head did. */
export function PlayersCard({ device, players }) {
  const live = players.length > 0;
  const last = useRef(players);
  const [, cleared] = useState(0);
  const [chosen, setChosen] = useState(null);
  if (live) last.current = players;
  const shown = live ? players : last.current;
  const current = shown.find((p) => p.id === chosen) || shown.find((p) => p.playing) || shown[0];
  const shut = (e) => {
    // Closed by its height when it sits under the head, by its width when it sits beside it.
    if (live || e.target !== e.currentTarget || !["grid-template-rows", "flex-grow"].includes(e.propertyName)) return;
    last.current = [];
    cleared((n) => n + 1);
  };
  return html`<div class=${"head-players players-card" + (live ? " open" : "")} onTransitionEnd=${shut}>
    <div class="in" inert=${!live}><div class="card list">
      ${shown.length > 1 && html`<div class="ptabs" role="tablist">
        ${shown.map((p) => html`<button role="tab" key=${p.id} class=${"ptab" + (current && p.id === current.id ? " on" : "")} aria-selected=${current && p.id === current.id}
          title=${p.playing ? t("playing_now") : null} onClick=${() => setChosen(p.id)}>${p.playing && html`<${Icon} name="volume" size=${13} />`}<span>${p.app}</span></button>`)}
      </div>`}
      ${current && html`<${PlayerCard} key=${current.id} device=${device} player=${current} />`}
    </div></div>
  </div>`;
}

/** The player of a device: cover, what plays, the buttons, and a thin bar that can be dragged. */
export function PlayerCard({ device, player, compact = false }) {
  const cover = player.art !== "0" ? state.art[player.art] : null;
  const [, tick] = useState(0);
  const [scrub, setScrub] = useState(null);
  const held = useRef(null);
  const bar = useRef(null);
  const reportedAt = useRef(Date.now());

  useEffect(() => { reportedAt.current = Date.now(); held.current = null; }, [player.positionMs, player.playing, player.title]);
  useEffect(() => {
    if (!player.playing) return undefined;
    // Once a second: the time beside the bar has whole seconds only, and every redraw of the page costs power.
    const id = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(id);
  }, [player.playing]);

  const duration = player.durationMs || 0;
  const natural = player.positionMs == null ? 0 : player.positionMs + (player.playing ? Date.now() - reportedAt.current : 0);
  let fraction = duration ? Math.min(1, natural / duration) : 0;
  if (held.current && Date.now() - held.current.at < 2500) fraction = held.current.fraction;
  if (scrub != null) fraction = scrub;

  const send = (action, positionMs) => call("media_command", { id: device.id, player: player.id, action, positionMs: positionMs ?? null });
  const along = (e) => {
    const box = bar.current.getBoundingClientRect();
    return Math.min(1, Math.max(0, (e.clientX - box.left) / box.width));
  };
  const down = (e) => {
    if (!player.canSeek || !duration) return;
    bar.current.setPointerCapture(e.pointerId);
    setScrub(along(e));
  };
  const move = (e) => { if (scrub != null) setScrub(along(e)); };
  const up = (e) => {
    if (scrub == null) return;
    const target = along(e);
    setScrub(null);
    held.current = { fraction: target, at: Date.now() };
    send("seek", Math.round(target * duration));
  };

  const sub = [player.artist, player.app].filter(Boolean).join(" · ");
  return html`<div class="player">
    <div class=${"cover" + (player.playing ? "" : " paused")} style=${cover ? `background-image:url(${cover})` : ""}>
      ${!cover && html`<${Icon} name="music" size=${compact ? 22 : 30} />`}
    </div>
    <div class="main">
      <div class="top">
        <div class="grow">
          <div class="t ellipsis">${player.title}</div>
          <div class="muted small ellipsis">${sub}</div>
        </div>
        <div class="btns">
          <button class="ib solid" title=${t("previous")} disabled=${!player.canPrev} onClick=${() => send("previous")}><${Icon} name="player-skip-back" size=${16} filled=${true} /></button>
          <button class="ib solid" title=${player.playing ? t("pause") : t("play")} onClick=${() => send("toggle")}><${Icon} name=${player.playing ? "player-pause" : "player-play"} size=${16} filled=${true} /></button>
          <button class="ib solid" title=${t("next")} disabled=${!player.canNext} onClick=${() => send("next")}><${Icon} name="player-skip-forward" size=${16} filled=${true} /></button>
        </div>
      </div>
      ${duration > 0 && html`<div class="progress">
        <div class=${"bar" + (scrub != null ? " drag" : "")} ref=${bar} onPointerDown=${down} onPointerMove=${move} onPointerUp=${up}>
          <div class="track"><div class="fill" style=${`width:${fraction * 100}%`}></div></div>
        </div>
        ${!compact && html`<div class="times"><span class=${scrub != null ? "live" : ""}>${fmtTime(fraction * duration)}</span><span>${fmtTime(duration)}</span></div>`}
      </div>`}
    </div>
  </div>`;
}
