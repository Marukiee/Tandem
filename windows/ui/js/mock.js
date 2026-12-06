// A pretend app for looking at the interface in a browser: a phone, a Mac, files on their way, music and
// notifications. It answers the same commands the Rust side does. Add ?mock=empty for a PC with nothing paired.
const listeners = {};

// What each device may do here (Settings › Devices), and what each lets this computer do: the Mac does not let it delete, and the old
// phone is of a version that does not say.
const TRUST_ALL = ["files_without_asking", "clipboard", "messages", "browse_files", "delete_files", "see_notifications", "control", "unlock", "lock",
  "wifi_password", "calls", "restart"];
const TRUST_LEVELS = { own: [], limited: ["delete_files", "unlock", "control", "wifi_password"], send: TRUST_ALL };
const trustMock = { linux: [...TRUST_LEVELS.limited], tab: [...TRUST_LEVELS.send], old: ["see_notifications", "control"] };
const trustAllows = { phone: [], mac: ["delete_files"], linux: [], tab: [] };
function trustList() {
  const levelOf = (denied) => Object.keys(TRUST_LEVELS).find((l) => TRUST_LEVELS[l].length === denied.length && TRUST_LEVELS[l].every((p) => denied.includes(p))) || "custom";
  // The pretend default for all devices has deleting off; the phone follows it, the others have file choices of their own.
  return devices.map((d) => {
    const own = trustMock[d.id] || [];
    const followsDefault = d.id === "phone";
    const denied = followsDefault && !own.includes("delete_files") ? [...own, "delete_files"] : own;
    return { id: d.id, denied, level: levelOf(denied), allowsMe: trustAllows[d.id] ?? null, defaultOff: followsDefault ? ["delete_files"] : [] };
  });
}
const empty = new URLSearchParams(location.search).get("mock") === "empty";

const cover = "data:image/svg+xml;utf8," + encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><rect width="200" height="200" fill="#b5372b"/><circle cx="100" cy="100" r="58" fill="#1b1b1b"/><circle cx="100" cy="100" r="18" fill="#b5372b"/></svg>',
);

const now = Date.now();
const devices = empty ? [] : [
  { id: "phone", name: "Pixel 9", platform: "android", online: true, route: "lan", rttMs: 16, appVersion: "0.1.25", caps: ["files", "screen.host", "camera.host", "screen.extend.view", "wifi.join", "sms", "sms.contacts", "pointer.in"],
    // ?calls=off: the phone may not place calls yet, which the call button in Messages says when it is pressed.
    features: [{ id: "calls", ready: new URLSearchParams(location.search).get("calls") !== "off", name: "Calls", why: "Tandem may not make calls on Pixel 9 yet. Allow it on the phone.", page: "access" }],
    clipboard: true, autoAccept: true, notifications: true, ble: false, vouchedByRemoved: false,
    status: { battery: { level: 80, charging: true, powerSave: false }, network: { kind: "cellular", ssid: null, metered: true, roaming: false, signal: 3 }, hotspot: true, dnd: false,
      watch: { paired: true, online: true, level: 62, charging: false, ringing: false, name: "Pixel Watch", sleeping: false, settings: { mouse: true, sleepQuiet: true, smartWake: true, heartAllDay: true, stepGoal: 8000 } } } },
  { id: "mac", name: "MacBook Pro", platform: "macos", online: true, route: "lan", rttMs: 4, appVersion: "0.1.25", caps: ["screen.host", "screen.view", "screen.extend.view", "audio.play", "side.listen"],
    features: [
      { id: "control", ready: false, name: "Control this Mac", why: "Accessibility is off for Tandem on this Mac", page: "accessibility" },
      { id: "screen", ready: true, name: "See this Mac's screen", why: "", page: null },
      { id: "media.control", ready: false, name: "Media buttons for Spotify and Music", why: "Tandem has not been allowed to control Spotify yet", page: "automation" },
    ],
    clipboard: true, autoAccept: false, notifications: true, ble: false, vouchedByRemoved: false,
    status: { battery: { level: 64, charging: false, powerSave: false }, network: { kind: "wifi", ssid: "Thuis", metered: false, roaming: false } } },
  { id: "linux", name: "ThinkPad", platform: "linux", online: false, route: null, rttMs: null, appVersion: "0.1.80", caps: ["ring"],
    clipboard: true, autoAccept: false, notifications: true, ble: false, vouchedByRemoved: false, status: {},
    lastSeen: { atMs: now - 2 * 3600000, ssid: "Thuis", route: "lan" } },
  { id: "old", name: "Xperia test", platform: "android", online: false, route: null, rttMs: null, appVersion: "0.1.20", caps: [],
    clipboard: true, autoAccept: true, notifications: true, ble: false, vouchedByRemoved: false, status: {} },
  // Set inactive for the whole circle: still connected, so ringing reaches it, and nothing else goes.
  { id: "sony", name: "Xperia 1 VI", platform: "android", inactive: true, online: true, route: "lan", rttMs: 21, appVersion: "0.1.90", caps: ["files", "screen.host", "camera.host", "ring"],
    clipboard: true, autoAccept: false, notifications: true, ble: false, vouchedByRemoved: false, status: { battery: { level: 55, charging: false, powerSave: false } } },
];
// `?self=inactive`: this computer is the one that was set inactive.
const selfInactive = new URLSearchParams(location.search).get("self") === "inactive";
/** What the app works out from the connection and the marks, as model.rs does: a quiet device counts as away, `linked` is the connection. */
function settle() {
  for (const d of devices) {
    d.linked ??= d.online;
    d.inactive = !!d.inactive;
    d.quiet = d.inactive || !!state.self.inactive;
    d.online = d.linked && !d.quiet;
  }
}

/** The floating call window, with ?call=ringing, dialing, active, missed or stack. */
const sanne = { device: "phone", call: "1", key: "phone/1", deviceName: "Maruks Telefoon", name: "Sanne de Vries", number: "+31 6 12345678" };
let callCards = (() => {
  switch (new URLSearchParams(location.search).get("call")) {
    case "ringing": return [{ ...sanne, phase: "ringing", since: null }];
    case "dialing": return [{ ...sanne, phase: "dialing", since: null }];
    case "active": return [{ ...sanne, phase: "active", since: Date.now() - 83000 }];
    case "missed": return [{ ...sanne, phase: "missed", since: null }];
    case "stack": return [
      { ...sanne, phase: "active", since: Date.now() - 4000 },
      { device: "work", call: "1", key: "work/1", deviceName: "Werktelefoon", name: null, number: "+31 20 7654321", phase: "ringing", since: null },
    ];
    default: return [];
  }
})();
// ?batteries=all: every kind of ring in the battery card of the panel, a low one, an empty one and one that is away.
const allBatteries = new URLSearchParams(location.search).get("batteries") === "all";
if (allBatteries && !empty) {
  devices.push({ id: "tab", name: "Galaxy Tab", platform: "android", online: true, route: "lan", rttMs: 9, appVersion: "0.1.25", caps: [],
    clipboard: true, autoAccept: false, notifications: true, ble: false, vouchedByRemoved: false, status: { battery: { level: 7, charging: false, powerSave: true } } });
  devices[2].status = { battery: { level: 41, charging: false, powerSave: false } };
}
// ?batteries=two: this computer and one phone, the card with the names beside the rings.
if (new URLSearchParams(location.search).get("batteries") === "two" && !empty) delete devices[1].status.battery;

/** What the update shows when the page is asked for ?update=available, downloading, installing or failed. */
function updateFor(kind) {
  const base = { dismissed: "", version: "0.1.27", page: "https://github.com/Marukiee/Tandem/releases/latest" };
  switch (kind) {
    case "available": return { ...base, state: "available", size: 22000000, notes: "0.1.27\n\u2022 Calmer in your pocket\n\u2022 Heart rate live on the watch" };
    case "downloading": return { ...base, state: "downloading", progress: 0.42 };
    case "installing": return { ...base, state: "installing" };
    case "failed": return { ...base, state: "failed", reason: "The download is damaged (the checksum does not match)" };
    default: return { state: "idle", dismissed: "" };
  }
}

let airplayStopped = false;
const state = {
  ready: true, error: null, self: { id: "me", name: "My Laptop", port: 47820, inactive: selfInactive, battery: { level: allBatteries ? 15 : 92, charging: false, powerSave: false } }, version: "0.1.25", build: "preview", canShare: true, canHost: true, canBluetooth: true, canExtend: new URLSearchParams(location.search).get("platform") === "linux", platform: new URLSearchParams(location.search).get("platform") || "windows", input: { ok: new URLSearchParams(location.search).get("input") !== "no", why: "wayland" },
  // `?awake=no` is a Linux without systemd-inhibit.
  canKeepAwake: new URLSearchParams(location.search).get("awake") !== "no", hasLid: true, canUnlock: true,
  devices,
  transfers: empty ? [] : [
    { id: "1-0-in", peer: "phone", name: "IMG_20261003_141201.jpg", incoming: true, state: "done", done: 4200000, total: 4200000, location: "C:\\Users\\Mark\\Downloads\\Tandem\\IMG_20261003_141201.jpg", updatedAt: now - 60000, startedAt: now - 62000 },
    { id: "2-0-out", peer: "phone", name: "Begroting 2027.xlsx", incoming: false, state: "done", done: 88000, total: 88000, updatedAt: now - 3600000, startedAt: now - 3601000 },
    { id: "3-0-in", peer: "mac", name: "Presentatie.pdf", incoming: true, state: "failed", error: "The connection dropped", done: 100, total: 900, updatedAt: now - 86400000, startedAt: now - 86400000 },
    // The reasons the core gives in its own words, which the page shows in the words of the person.
    { id: "4-0-out", peer: "phone", name: "Vakantiefilm 2026 definitieve versie.mov", incoming: false, state: "failed", error: "declined", done: 0, total: 2400000000, updatedAt: now - 90000000, startedAt: now - 90000000 },
    { id: "5-0-out", peer: "mac", name: "Notulen.docx", incoming: false, state: "failed", error: "expired", done: 0, total: 52000, updatedAt: now - 100000000, startedAt: now - 100000000 },
    { id: "8-0-in", peer: "phone", name: "Opname.wav", incoming: true, state: "failed", error: "gone", done: 300, total: 900, updatedAt: now - 120000000, startedAt: now - 120000000 },
    { id: "9-1-in", peer: "mac", name: "Ontwerp.psd", incoming: true, state: "failed", error: "changed", done: 300, total: 900, updatedAt: now - 130000000, startedAt: now - 130000000 },
    { id: "9-2-out", peer: "mac", name: "Archief.zip", incoming: false, state: "failed", error: "no space", done: 0, total: 900000000, updatedAt: now - 140000000, startedAt: now - 140000000 },
    { id: "9-3-out", peer: "phone", name: "Oud.pdf", incoming: false, state: "failed", error: "gone", done: 0, total: 9000, updatedAt: now - 150000000, startedAt: now - 150000000 },
    { id: "6-0-in", peer: "phone", name: "Scan_0042.pdf", incoming: true, state: "failed", error: "cancelled", done: 300, total: 900, updatedAt: now - 110000000, startedAt: now - 110000000 },
  ],
  // Transfers that stopped halfway: one whose sender is connected and one whose sender is away (`?halfway=no` for none).
  halfway: new URLSearchParams(location.search).get("halfway") === "no" ? [] : [
    { from: "phone", offer: "21", name: "Vakantiefilm 2026 definitieve versie.mov", more: 2, done: 1100000000, total: 2400000000, updatedMs: now - 3600000 },
    { from: "linux", offer: "22", name: "Back-up.tar", more: 0, done: 40000000, total: 160000000, updatedMs: now - 7200000 },
  ],
  // What is underway and incoming (P3b): queued for a device that is away, waiting for a yes, running, failed, and a file coming in
  // (`?underway=no` for none).
  underway: new URLSearchParams(location.search).get("underway") === "no" || empty ? [] : [
    { id: "out-31-linux", offer: "31", peer: "linux", incoming: false, kind: "queued", name: "Reisschema.pdf", more: 1, done: 0, total: 3400000, error: null },
    { id: "out-32-mac", offer: "32", peer: "mac", incoming: false, kind: "waiting", name: "Ontwerp.psd", more: 0, done: 0, total: 84000000, error: null },
    { id: "out-33-phone", offer: "33", peer: "phone", incoming: false, kind: "running", name: "Vakantiefilm.mov", more: 0, done: 640000000, total: 1200000000, error: null },
    { id: "out-34-phone", offer: "34", peer: "phone", incoming: false, kind: "failed", name: "Verslag.docx", more: 0, done: 20000, total: 52000, error: "connection lost" },
    { id: "out-35-mac", offer: "35", peer: "mac", incoming: false, kind: "failed", name: "Muziek.zip", more: 2, done: 0, total: 9000000, error: "checksum failed" },
    { id: "in-36-mac", offer: "36", peer: "mac", incoming: true, kind: "waiting", name: "Foto's.zip", more: 0, done: 0, total: 48000000, error: null },
    { id: "in-37-phone", offer: "37", peer: "phone", incoming: true, kind: "running", name: "Opname.wav", more: 0, done: 300000, total: 900000, error: null },
  ],
  offers: empty ? [] : [{ from: "mac", fromName: "MacBook Pro", offer: "7", origin: "files", items: [{ name: "Foto's vakantie.zip", size: 48000000, mime: "application/zip" }] }],
  notifications: empty ? [] : [
    { device: "phone", deviceName: "Pixel 9", key: "a", appId: "wa", appName: "WhatsApp", title: "Anna", text: "Zie je dat? Ik ben er over tien minuten.", ts: now - 120000,
      buttons: [{ id: "reply", title: "Antwoorden", isReply: true }, { id: "read", title: "Markeren als gelezen", isReply: false }] },
    { device: "phone", deviceName: "Pixel 9", key: "c", appId: "gmail", appName: "Gmail", title: "Huurcontract", text: "Hierbij het contract, graag voor vrijdag tekenen.", ts: now - 300000,
      buttons: [{ id: "archive", title: "Archiveren", isReply: false }, { id: "reply", title: "Beantwoorden", isReply: true }] },
    { device: "phone", deviceName: "Pixel 9", key: "b", appId: "bank", appName: "Bank", title: "Code 482913", text: "Gebruik 482913 om in te loggen.", ts: now - 900000, otp: "482913", buttons: [] },
  ],
  settings: { shareMedia: true, closeToTray: true, copyCodes: true, batteryAlerts: true, pauseDuringCalls: true, cameraToObs: false, phoneNotifications: true, remoteInput: false, systemMedia: true, autoUpdate: true, language: new URLSearchParams(location.search).get("lang") || "auto", downloadDir: "", shareDevice: "", shareEdge: "", quickShare: true, airPlay: true, airPlayName: "", keepWhenLidClosed: false, autoTailscale: true, sideCheck: true, sideCheckMinutes: 2, sideSound: "quiet",
    pointerShare: true, layout: [{ device: "mac", edge: "left", offset: 100 }],
    contactsSearch: true, searchDevices: true, searchActions: true, searchMessages: false, searchClipboard: false, searchFiles: true, searchSettings: true, sendScreenshots: true, keepAwake: false, keepAwakeLid: true },
  update: updateFor(new URLSearchParams(location.search).get("update")),
  autostart: true, downloadDir: "C:\\Users\\Mark\\Downloads\\Tandem", systemLanguage: navigator.language, build_: "",
};
settle();

const players = empty ? {} : {
  phone: [{ id: "pixel", app: "PixelPlayer", title: "I Only Watch It For The Weather", artist: "The Delegates", album: "", playing: true, positionMs: 78000, durationMs: 213000, canPrev: true, canNext: true, canSeek: true, art: "1" }],
};
const art = { 1: cover };

// Messages of the phone. ?sms=off, no_permission, offline or unavailable shows what the page says when it cannot.
const smsRefusal = new URLSearchParams(location.search).get("sms");
const hour = 3600000;
const smsConversations = [
  { thread: 1, addresses: ["+31612345678"], name: "Anna de Vries", snippet: "Zie je morgen bij het station!", date: now - hour / 6, unread: 2, fromMe: false },
  { thread: 2, addresses: ["+31687654321"], name: "", snippet: "Uw pakket wordt vandaag tussen 14:00 en 16:00 bezorgd.", date: now - 3 * hour, unread: 0, fromMe: false },
  { thread: 3, addresses: ["+31611111111", "+31622222222"], name: "Bob, Carla", snippet: "Wie neemt de taart mee?", date: now - 26 * hour, unread: 0, fromMe: false },
  { thread: 4, addresses: ["+31633333333"], name: "Mam", snippet: "Bel je me straks even?", date: now - 50 * hour, unread: 0, fromMe: true },
  { thread: 5, addresses: ["+31201234567"], name: "Tandarts", snippet: "Herinnering: uw afspraak is op dinsdag om 09:30.", date: now - 9 * 24 * hour, unread: 0, fromMe: false },
  { thread: 6, addresses: ["+31644444444"], name: "Lotte Bakker", snippet: "", date: now - 12 * 24 * hour, unread: 0, fromMe: false },
  { thread: 7, addresses: ["StripeLink"], name: "", snippet: "Uw code is 482913", date: now - 14 * 24 * hour, unread: 0, fromMe: false },
];
const smsMessage = (id, thread, body, ago, mine, extra = {}) => ({
  id, mms: false, thread, address: mine ? "" : (smsConversations.find((c) => c.thread === thread) || {}).addresses?.[0] || "", body, date: now - ago,
  status: mine ? "sent" : "received", read: true, pictures: [], ...extra,
});
const smsThreads = {
  1: [
    smsMessage(9, 1, "Zie je morgen bij het station!", hour / 6, false),
    smsMessage(8, 1, "Om half negen?", hour / 5, false),
    smsMessage(7, 1, "Top, ik neem de trein van 8:12. Dan ben ik er ruim op tijd en kunnen we nog even koffie halen voordat het begint.", hour / 3, true),
    smsMessage(6, 1, "", 2 * hour, false, { mms: true, pictures: [11] }),
    smsMessage(5, 1, "Kijk wat ik vond", 2 * hour + 60000, false),
    smsMessage(4, 1, "Lukt het morgen?", 25 * hour, true, { status: "failed" }),
    smsMessage(3, 1, "Ja hoor, prima", 26 * hour, false),
    smsMessage(2, 1, "Zullen we morgen samen gaan?", 26 * hour + 120000, true),
  ],
  2: [smsMessage(21, 2, "Uw pakket wordt vandaag tussen 14:00 en 16:00 bezorgd.", 3 * hour, false)],
  3: [
    smsMessage(33, 3, "Ik!", 26 * hour - 60000, true),
    smsMessage(32, 3, "En wie de kaarsjes?", 26 * hour + 30000, false, { address: "+31622222222" }),
    smsMessage(31, 3, "Wie neemt de taart mee?", 26 * hour, false, { address: "+31622222222" }),
    smsMessage(30, 3, "Ik neem de slingers mee", 27 * hour, false, { address: "+31611111111" }),
  ],
  4: [smsMessage(41, 4, "Bel je me straks even?", 50 * hour, true)],
  5: [smsMessage(51, 5, "Herinnering: uw afspraak is op dinsdag om 09:30.", 9 * 24 * hour, false)],
  6: [],
  7: [smsMessage(71, 7, "Uw code is 482913", 14 * 24 * hour, false)],
};
const smsPicture = "data:image/svg+xml;utf8," + encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" width="240" height="180"><rect width="240" height="180" fill="#7fb3d5"/><circle cx="180" cy="50" r="24" fill="#f7dc6f"/><path d="M0 180 L80 90 L140 150 L190 110 L240 160 L240 180 Z" fill="#1e8449"/></svg>',
);
let smsNext = 100;

// The contacts of the phone, two people with two numbers. A search finds a part of the name or the number, as the phone does.
const smsContacts = [
  { name: "Anna de Vries", number: "+31612345678", label: "Mobiel" },
  { name: "Anna de Vries", number: "+31201234567", label: "Werk" },
  { name: "Anne Jansen", number: "+31698765432", label: "Werk" },
  { name: "Bob", number: "+31611111111", label: "Mobiel" },
  { name: "Carla Smit", number: "+31622222222", label: "Mobiel" },
  { name: "Mam", number: "+31633333333", label: "Mobiel" },
  { name: "Lotte Bakker", number: "+31644444444", label: "Mobiel" },
  { name: "Pieter van Dijk", number: "+31655555555", label: "Mobiel" },
  { name: "Pieter van Dijk", number: "+31307778899", label: "Thuis" },
  { name: "Yusuf Kaya", number: "+31677777777", label: "Mobiel" },
];

function smsAnswer(command, args) {
  if (command === "sms_ask_access") return null;
  if (smsRefusal) throw smsRefusal;
  switch (command) {
    case "sms_conversations": return { items: smsConversations.filter((c) => !args.before || c.date <= args.before).slice(0, args.limit), more: false };
    case "sms_messages": return { thread: args.thread, items: smsThreads[args.thread] || [], more: false };
    case "sms_contacts": return smsContacts.filter((c) => c.name.toLowerCase().includes(args.query.toLowerCase()) || c.number.includes(args.query));
    case "sms_all_contacts": return smsContacts;
    case "sms_picture": return smsPicture;
    case "sms_send": {
      let conversation = smsConversations.find((c) => c.addresses.join() === args.to.join());
      if (!conversation) {
        conversation = { thread: smsNext++, addresses: args.to, name: "", snippet: args.text, date: Date.now(), unread: 0, fromMe: true };
        smsConversations.unshift(conversation);
        smsThreads[conversation.thread] = [];
      }
      // The phone shows what it sent a moment later, and an answer comes in after that.
      setTimeout(() => {
        const sent = smsMessage(smsNext++, conversation.thread, args.text, 0, true, { date: Date.now() });
        emit("sms", { device: "phone", conversations: [{ ...conversation, snippet: args.text, date: sent.date, fromMe: true }], messages: [sent] });
      }, 700);
      setTimeout(() => {
        const reply = smsMessage(smsNext++, conversation.thread, "Helemaal goed!", 0, false, { date: Date.now(), read: false });
        emit("sms", { device: "phone", conversations: [{ ...conversation, snippet: reply.body, date: reply.date, fromMe: false, unread: 1 }], messages: [reply] });
      }, 3000);
      return conversation.thread;
    }
    default: return null;
  }
}

export function listen(event, handler) {
  (listeners[event] ||= []).push(handler);
}

function emit(event, payload) {
  (listeners[event] || []).forEach((h) => h(payload));
}

// A pick in the search of the desktop, as the app reports it: `?open=settings/mouse`, `?open=messages/phone/1` or `?open=device/mac` at the
// start, and `mockEmit("search-open", {...})` from the console while the page is open.
window.mockEmit = emit;
function snapshotHalfway() { return state.halfway; }
const dropUnderway = (id) => { state.underway = state.underway.filter((x) => x.id !== id); emit("underway", state.underway); };
function searchOpen() {
  const [page, a, b] = (new URLSearchParams(location.search).get("open") || "").split("/");
  if (!page) return null;
  if (page === "settings") return { page, section: a, key: "page" };
  if (page === "messages") return { page, selected: a, thread: b != null ? Number(b) : undefined };
  return { page, selected: a };
}

const qr = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 29 29"><rect width="29" height="29" fill="#fff"/>' +
  Array.from({ length: 29 * 29 }, (_, i) => {
    const x = i % 29, y = Math.floor(i / 29);
    const finder = (x < 8 && y < 8) || (x > 20 && y < 8) || (x < 8 && y > 20);
    const on = finder ? (x % 7 === 0 || y % 7 === 0 || x % 7 === 6 || y % 7 === 6 || (x % 7 > 1 && x % 7 < 5 && y % 7 > 1 && y % 7 < 5)) : ((x * 7 + y * 13 + x * y) % 5 < 2);
    return on ? `<rect x="${x}" y="${y}" width="1" height="1" fill="#1d1b3a"/>` : "";
  }).join("") + "</svg>";

// The arrangement of the screens, with a simplified version of the snapping the app does, for looking at the interface in a browser.
const MAIN = { width: 1920, height: 1080 };
let layout = [{ id: "mac", edge: "left", offset: 100 }];
const SIZES = { mac: [1512, 982], phone: [412, 915] };
function arrangement() {
  // The settings carry the arrangement too, as the app's do; the menu of a row reads its checkmark from there.
  state.settings.layout = layout.map((s) => ({ device: s.id, edge: s.edge, offset: s.offset }));
  return {
    main: MAIN,
    capture: { state: new URLSearchParams(location.search).get("capture") || "ready", reason: "no permission", press: new URLSearchParams(location.search).get("capture") === "failed" },
    devices: devices.filter((d) => d.platform !== "android" || true).map((d) => {
      const spot = layout.find((s) => s.id === d.id);
      const size = SIZES[d.id];
      return { id: d.id, name: d.name, platform: d.platform, online: d.online, width: size && size[0], height: size && size[1], placed: spot ? { edge: spot.edge, offset: spot.offset } : null };
    }),
  };
}
function rectMock(p, a) {
  switch (p.edge) {
    case "left": return { x: -a.width, y: p.offset, width: a.width, height: a.height };
    case "right": return { x: MAIN.width, y: p.offset, width: a.width, height: a.height };
    case "top": return { x: p.offset, y: -a.height, width: a.width, height: a.height };
    default: return { x: p.offset, y: MAIN.height, width: a.width, height: a.height };
  }
}
function snapMock(a) {
  const gaps = [
    ["left", Math.abs(a.x + a.width), a.y, a.height, MAIN.height],
    ["right", Math.abs(a.x - MAIN.width), a.y, a.height, MAIN.height],
    ["top", Math.abs(a.y + a.height), a.x, a.width, MAIN.width],
    ["bottom", Math.abs(a.y - MAIN.height), a.x, a.width, MAIN.width],
  ].filter(([, gap, start, len, main]) => gap <= a.snap && Math.min(start + len, main) - Math.max(start, 0) >= Math.min(len, main) / 4);
  gaps.sort((x, y) => x[1] - y[1]);
  return gaps.length ? { edge: gaps[0][0], offset: Math.round(gaps[0][2]) } : null;
}

/** A copy that takes a moment, with the progress browse.rs sends, so the bar on the page of the files can be seen. */
async function mockCopy(name, number, count) {
  const total = 24000000;
  for (let done = 0; done <= total; done += 6000000) {
    emit("fs-progress", { name, number, count, done, total });
    await new Promise((r) => setTimeout(r, 100));
  }
}


// Made up days for the health pages: some nights short, some days higher than usual, nothing after today.
const DAY = 86400000;
function mockDay(midnight) {
  const n = Math.round(midnight / DAY);
  const today = new Date(); today.setHours(0, 0, 0, 0);
  if (midnight > today.getTime() || n % 17 === 5) return { startMs: midnight, sleepMinutes: null, score: null, resting: null, bedMinutes: null, wakeMinutes: null, steps: null, activeMinutes: null, napMinutes: 0, heartMean: null };
  return {
    startMs: midnight, sleepMinutes: 330 + ((n * 37) % 130), score: 70 + ((n * 13) % 28), resting: 52 + ((n * 5) % 6), bedMinutes: -60 + ((n * 11) % 50), wakeMinutes: 400 + ((n * 7) % 60),
    steps: 2500 + ((n * 2741) % 10500), activeMinutes: 10 + ((n * 9) % 50), napMinutes: 0, heartMean: 63 + ((n * 7) % 11),
  };
}
function mockDays(untilMs, count) {
  const last = new Date(untilMs); last.setHours(0, 0, 0, 0);
  return Array.from({ length: count }, (_, k) => {
    const day = new Date(last); day.setDate(last.getDate() - (count - 1 - k));
    return mockDay(day.getTime());
  });
}
const mockSummary = (days) => {
  const mean = (key) => { const v = days.map((d) => d[key]).filter((x) => x != null); return v.length ? Math.round(v.reduce((a, b) => a + b, 0) / v.length) : null; };
  return { naps: 0, napMinutes: 0, meanSteps: mean("steps"), activeMinutes: days.reduce((a, d) => a + (d.activeMinutes || 0), 0), nights: days.filter((d) => d.sleepMinutes != null).length,
    meanSleepMinutes: mean("sleepMinutes"), meanScore: mean("score"), meanResting: mean("resting"), workouts: 1, workoutMinutes: 47, workoutSteps: 5120 };
};

export async function call(command, args) {
  await new Promise((r) => setTimeout(r, 40));
  if (command.startsWith("sms_")) return smsAnswer(command, args);
  switch (command) {
    case "get_state": return state;
    case "get_players": return { players, art };
    case "features_local": return [
      { id: "control", ready: true, name: "Control this computer", why: "", page: null },
      { id: "microphone", ready: false, name: "Find the side by sound", why: "This computer has no microphone that Tandem can use", page: "sound" },
      { id: "codes", ready: false, name: "Codes from texts copied here", why: "Copy codes is off in Tandem on this computer", page: "switch:codes" },
      { id: "focus", ready: true, name: "Focus on all your devices", why: "", page: null },
      { id: "bluetooth", ready: false, name: "Bluetooth link", why: "Bluetooth is off or missing on this computer", page: "bluetooth" },
    ];
    case "features_open_here": case "features_open_on": return null;
    case "notification_action": (window.mockActions = window.mockActions || []).push(args); return null;
    // Kept, so a look in the browser can tell how many calls one press made.
    case "dial": (window.mockDials = window.mockDials || []).push(args); return null;
    case "live_start": return 1;
    case "display_start": case "display_stop": return null;
    case "webcam_start": case "webcam_stop": return "1";
    case "tour_pending": return new URLSearchParams(location.search).get("page") === "tour";
    case "display_state": return [];
    case "fs_roots": return [{ name: "Phone", write: true }];
    case "files_sidebar": return !!args.on;
    case "fs_list": return args.path === "/Phone"
      ? [{ name: "DCIM", dir: true, size: 0, modifiedMs: 1730000000000, readonly: false }, { name: "Download", dir: true, size: 0, modifiedMs: 1730000000000, readonly: false },
         { name: "notes.txt", dir: false, size: 2048, modifiedMs: 1730000000000, readonly: false }, { name: "Setup.exe", dir: false, size: 5200000, modifiedMs: 1730000000000, readonly: false }]
      : [{ name: "IMG_0001.jpg", dir: false, size: 3400000, modifiedMs: 1730000000000, readonly: false }, { name: "clip.mp4", dir: false, size: 48200000, modifiedMs: 1730000000000, readonly: false }];
    // A copy that takes a few seconds, with the progress browse.rs sends, so the bar on the page of the files can be seen.
    case "fs_get": return (async () => {
      // A folder holds three files here; with a folder among them the number of files is not known beforehand.
      const count = args.folders.some(Boolean) ? 0 : args.paths.length;
      let number = 0;
      for (const [i, path] of args.paths.entries()) {
        for (let n = 0; n < (args.folders[i] ? 3 : 1); n++) {
          number++;
          await mockCopy(args.folders[i] ? `photo-${n + 1}.jpg` : path.split("/").pop(), number, count);
        }
      }
      return { saved: args.paths, files: number };
    })();
    // A kind that can start a program comes back with a question, as browse.rs does.
    case "fs_open": return (async () => {
      const name = args.path.split("/").pop();
      if (/\.(exe|msi|bat|cmd|ps1|lnk|sh|desktop|appimage|deb|rpm|jar)$/i.test(name) && !args.confirmed) return { ask: true, name };
      await mockCopy(name, 1, 1);
      return { opened: true };
    })();
    case "fs_put": case "fs_put_pick": return (async () => {
      const paths = args.paths || ["/home/mark/Pictures/picked.jpg"];
      for (const [i, path] of paths.entries()) await mockCopy(path.split(/[\\/]/).pop(), i + 1, paths.length);
      (window.mockUploads = window.mockUploads || []).push({ folder: args.folder, paths });
      return { sent: paths.length };
    })();
    case "clip_history_search": return [
      { id: 3, text: "https://example.com/some/long/link", from: "Pixel 9", at_ms: Date.now() - 120000, pinned: true },
      { id: 2, text: "Meeting at ten, room 4", from: "", at_ms: Date.now() - 3600000, pinned: false },
      { id: 4, text: "Dear all,\nHere are the notes from yesterday.\n1. The new pairing screen is live.\n2. The clipboard page scrolls now.\n3. Long texts can be pulled taller with the corner.\n4. Anything else can wait until Monday.\nThanks, Mark", from: "MacBook Pro", at_ms: Date.now() - 7200000, pinned: false },
    ].filter((i) => !args.query || i.text.toLowerCase().includes(args.query.toLowerCase()));
    case "clip_history_pin": case "clip_history_remove": case "clip_history_clear": case "clip_history_copy": return null;
    case "files_policy": case "files_update": return { enabled: true, write: false, delete: false, hidden: false, shares: [{ name: "Documents", path: "C:\\Users\\Mark\\Documents", write: false }, { name: "Pictures", path: "C:\\Users\\Mark\\Pictures", write: true }] };
    case "files_add_folder": return { enabled: true, write: false, delete: false, hidden: false, shares: [] };
    case "clip_history_info": return { count: 2, pinned: 1, bytes: 62 };
    // `?focus=none` is a desktop without a Do Not Disturb; Windows only reads it.
    case "focus_info": return { read: new URLSearchParams(location.search).get("focus") !== "none", set: new URLSearchParams(location.search).get("platform") === "linux" };
    case "access_status": return { wayland: new URLSearchParams(location.search).get("platform") === "linux", inputAllowed: true, screenAllowed: false, input: { ok: true, why: "" }, canHost: true };
    case "portal_forget": return null;
    case "settings_export": return { path: "C:\\Users\\Mark\\tandem-backup.json", missing: ["Pixel Watch"] };
    case "settings_import": return { recognised: 1, devices: [
      { name: "Xperia 1 VI", platform: "android", model: "Sony XQ-EC54", kind: "android", fits: false },
      { name: "Desk", platform: "windows", model: "DESK-PC", kind: "desktop", fits: true },
      { name: "Laptop", platform: "linux", model: "fedora", kind: "desktop", fits: true },
      { name: "MacBook Pro", platform: "mac", model: "Mac15,7", kind: "mac", fits: false } ] };
    case "settings_restore": return state.settings;
    case "health_range": { const days = mockDays(args.until, args.count); return { days, summary: mockSummary(days) }; }
    case "health_insights": {
      if (empty) return null;
      const week = mockDays(Date.now(), 7);
      return { week, thisWeek: mockSummary(week), lastWeek: mockSummary(mockDays(Date.now() - 7 * DAY, 7)), latestNight: null, naps: [], regularity: null, regularityNightsNeeded: 3,
        resting: { latest: 54, usual: 53, nightsNeeded: 0 }, alertAboveUsual: null, latestDayHeart: null, latestDaySteps: null };
    }
    case "health_records": return empty ? [] : [
      { id: "night", kind: "sleep", startMs: now - 9 * 3600000, endMs: now - 3600000, sleepMinutes: 441, efficiencyPercent: 92, lightMinutes: 230, deepMinutes: 90, remMinutes: 121, heartRateMean: 57, heartRateLow: 46, heartRateHigh: null, steps: 0,
        stages: [["light", 40], ["deep", 50], ["light", 30], ["rem", 25], ["wake", 3], ["light", 60], ["deep", 40], ["rem", 40], ["light", 100], ["rem", 56]].map(([stage, m]) => ({ stage, seconds: m * 60 })) },
      { id: "unknown", kind: "sleep", startMs: now - 33 * 3600000, endMs: now - 25 * 3600000, sleepMinutes: 390, efficiencyPercent: 88, lightMinutes: null, deepMinutes: null, remMinutes: null, heartRateMean: null, heartRateLow: null, heartRateHigh: null, steps: 0, stages: [] },
      { id: "run", kind: "workout", startMs: now - 50 * 3600000, endMs: now - 50 * 3600000 + 47 * 60000, sleepMinutes: 0, efficiencyPercent: 0, lightMinutes: null, deepMinutes: null, remMinutes: null, heartRateMean: 138, heartRateLow: null, heartRateHigh: 171, steps: 5120, stages: [] },
    ];
    case "whats_new": return [
      { version: "0.1.74", date: "2026-10-09", en: { title: "A steadier shared mouse", new: ["Drag screens next to each other", "Linux updates itself"] }, nl: { title: "Een stabielere gedeelde muis", new: ["Sleep schermen naast elkaar", "Linux werkt zichzelf bij"] } },
      { version: "0.1.73", date: "2026-10-09", en: { title: "Fixes", new: ["The pointer comes back at once"] }, nl: { title: "Fixes", new: ["De muis komt direct terug"] } },
    ];
    case "arrange_state": return arrangement();
    case "arrange_snap": { const p = snapMock(args); return p ? { ...p, ...rectMock(p, args) } : null; }
    case "arrange_place": {
      const p = snapMock(args);
      layout = layout.filter((s) => s.id !== args.id);
      if (p) layout.push({ id: args.id, ...p });
      return arrangement();
    }
    case "arrange_side": layout = layout.filter((s) => s.id !== args.id); layout.push({ id: args.id, edge: args.edge, offset: 100 }); return arrangement();
    case "side_find": return "left";
    case "arrange_remove": layout = layout.filter((s) => s.id !== args.id); return arrangement();
    case "media_policy": case "media_policy_set": return { screen: "ask", control: "ask" };
    case "ssh_probe": return args.id === "mac" ? "192.168.1.20" : null;
    case "ssh_open": return null;
    case "find_sounds": return { chosen: "C:\\Windows\\Media\\Alarm01.wav", ready: true, sounds: [
      { path: "C:\\Windows\\Media\\Alarm01.wav", name: "Alarm01", group: "Windows" }, { path: "C:\\Windows\\Media\\Ring01.wav", name: "Ring01", group: "Windows" },
      { path: "C:\\Windows\\Media\\Afternoon\\Windows Ding.wav", name: "Windows Ding", group: "Afternoon" }] };
    case "find_choose": case "find_preview": case "find_stop": case "ring": return null;
    case "output_state": return null;
    case "output_start": emit("output", args.id); return null;
    case "mic_state": return null;
    case "mic_start": emit("mic", args.id); return null;
    case "mic_stop": emit("mic", null); return null;
    case "output_stop": emit("output", null); return null;
    case "ssh_info": return { label: "ssh-preview", platform: new URLSearchParams(location.search).get("platform") || "windows" };
    case "create_pairing": return { uri: "tandem://pair?c=PREVIEW", code: "4821 7093", expiresAtMs: Date.now() + 300000, qr };
    case "pair": return "phone";
    case "send_clipboard": return args.ids.length;
    case "wifi_here": return "Thuis";
    case "wifi_share": return "Wi-Fi sent to " + (devices.find((d) => d.id === args.id)?.name ?? "?");
    case "underway_list": return state.underway;
    case "underway_stop": case "underway_hide": dropUnderway(args.id || state.underway.find((x) => x.peer === args.peer && x.offer === args.offer)?.id); return null;
    case "underway_send_again": {
      // `?gone=yes`: the file is no longer there.
      if (new URLSearchParams(location.search).get("gone") === "yes") return { sent: 0, queued: 0, offline: 0, folders: 0, gone: true };
      dropUnderway(`out-${args.offer}-${args.peer}`);
      return { sent: 1, queued: 0, offline: 0, folders: 0 };
    }
    case "accept_offer": case "decline_offer": dropUnderway(`in-${args.offer}-${args.from}`); state.offers = state.offers.filter((o) => !(o.from === args.from && o.offer === args.offer)); emit("offer-gone", { from: args.from, offer: args.offer }); return null;
    case "halfway_list": return snapshotHalfway();
    case "halfway_go_on": case "halfway_throw_away": {
      state.halfway = snapshotHalfway().filter((x) => !(x.from === args.from && x.offer === args.offer));
      emit("halfway", state.halfway);
      return null;
    }
    case "pick_and_send":
    case "send_paths": {
      // `?short=yes`: the other device has less room than the files take, so the page asks before sending.
      if (new URLSearchParams(location.search).get("short") === "yes" && !args.force) {
        return { short: [{ id: args.ids[0], name: (devices.find((d) => d.id === args.ids[0]) || {}).name || "?" }], paths: args.paths || ["C:\\Voorbeeld\\Groot.mov"] };
      }
      // Which devices a drop went to, for a look at drops.js.
      (window.mockSends = window.mockSends || []).push(args.ids);
      const id = "9-0-out";
      let done = 0;
      const total = 12000000;
      const timer = setInterval(() => {
        done = Math.min(total, done + 1500000);
        emit("transfer", { id, peer: args.ids[0], name: "Voorbeeld.mov", incoming: false, state: done >= total ? "done" : "active", done, total, speed: 6e6, updatedAt: Date.now(), startedAt: Date.now() - 2000 });
        if (done >= total) clearInterval(timer);
      }, 400);
      // A device that is away takes the files into the queue (P3).
      const away = args.ids.filter((id) => !(devices.find((d) => d.id === id) || {}).online).length;
      return { sent: args.ids.length - away, queued: away, offline: 0, folders: 0 };
    }
    case "qs_state": return {
      enabled: true,
      peers: [{ id: "abcd", name: "Pixel 9", kind: "phone" }, { id: "efgh", name: "Galaxy S26", kind: "phone" }],
      incoming: [
        { id: 1, sender: "Pixel 9", pin: "4821", files: [{ name: "IMG_20261005_141201.jpg", size: 4200000 }, { name: "Menu.pdf", size: 880000 }], texts: [], accepted: false, done: 0, total: 5080000, saved: null, link: null, failure: null },
        { id: 2, sender: "Galaxy S26", pin: "1093", files: [], texts: [{ kind: "url", title: "https://tandem.markmaaktmedia.nl" }], accepted: true, done: 0, total: 0, saved: [], link: "https://tandem.markmaaktmedia.nl", failure: null },
      ],
      outgoing: [], problem: null,
    };
    case "airplay_state": return {
      enabled: !!state.settings.airPlay,
      playing: state.settings.airPlay && !airplayStopped ? { session: 1, sender: "Alex's iPhone", title: "Dreams", artist: "Fleetwood Mac" } : null,
      problem: null,
    };
    case "airplay_stop": airplayStopped = true; setTimeout(() => emit("airplay", { enabled: true, playing: null, problem: null }), 100); return null;
    case "send_pick_state": return { count: 1, name: "Holiday photos.zip" };
    case "send_pick": return null;
    case "ask_state": return [
      { id: 1, title: "Alex's MacBook Pro wants to see your screen", body: "It sees everything on your screen and can use your mouse and keyboard until you stop it. You can stop it in the window of Tandem.", allow: "Allow", always: "Always allow", deny: "Deny", control: true },
    ];
    case "ask_answer": return null;
    case "call_cards": return callCards;
    case "call_action": {
      // Answer turns the card into a call that goes on; Mute changes it; Decline and Hang up take it away, as the phone would report.
      const key = args.device + "/" + args.call;
      if (args.action === "mute") callCards = callCards.map((c) => (c.key === key ? { ...c, muted: !c.muted } : c));
      else callCards = args.action === "answer"
        ? callCards.map((c) => (c.key === key ? { ...c, phase: "active", since: Date.now() } : c))
        : callCards.filter((c) => c.key !== key);
      setTimeout(() => emit("call-cards", callCards), 300);
      return null;
    }
    case "qs_respond": case "qs_dismiss": case "qs_pick_and_send": case "qs_send_clipboard": case "qs_open_link": case "qs_send_paths": return null;
    case "transfers_trash": return args.ids;
    case "set_settings": Object.assign(state.settings, args.patch); return state.settings;
    case "search_open_pending": return searchOpen();
    case "set_autostart": state.autostart = args.enabled; return args.enabled;
    case "check_update": state.update = { state: "up-to-date", dismissed: state.update.dismissed }; return state.update;
    case "install_update": {
      // The whole way, as the real one goes: the file comes in, then it installs by itself, then the card is gone.
      const base = { dismissed: "", version: state.update.version, page: state.update.page };
      let p = 0;
      const tick = setInterval(() => {
        p += 0.02;
        if (p < 1) { state.update = { ...base, state: "downloading", progress: p }; emit("update", state.update); return; }
        clearInterval(tick);
        state.update = { ...base, state: "installing" }; emit("update", state.update);
        setTimeout(() => { state.update = { state: "idle", dismissed: "" }; emit("update", state.update); }, 3000);
      }, 80);
      return null;
    }
    case "dismiss_update": state.update = { ...state.update, dismissed: args.version }; return null;
    case "trust_list": return trustList();
    case "trust_set": {
      const denied = new Set(trustMock[args.id] || []);
      if (args.allowed) denied.delete(args.permission); else denied.add(args.permission);
      trustMock[args.id] = [...denied];
      return trustList();
    }
    case "trust_set_level": trustMock[args.id] = [...TRUST_LEVELS[args.level]]; return trustList();
    case "set_inactive": {
      if (args.id === state.self.id) {
        state.self.inactive = args.inactive;
        emit("self-inactive", args.inactive);
      } else {
        const d = devices.find((x) => x.id === args.id);
        if (d) d.inactive = args.inactive;
      }
      settle();
      emit("devices", devices);
      return null;
    }
    case "set_device_settings": {
      const d = devices.find((x) => x.id === args.id);
      if (d) Object.assign(d, { clipboard: args.clipboard, autoAccept: args.autoAccept, notifications: args.notifications });
      emit("devices", devices);
      return null;
    }
    default: return null;
  }
}
