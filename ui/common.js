// Keep all filesystem strings as text. No external URL, markup or shell
// command is ever taken from an entry name.
export function escape(value) {
  return String(value ?? "").replace(
    /[&<>"']/g,
    (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[ch],
  )
}
export const number = new Intl.NumberFormat("zh-CN").format
export const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"]
export function parts(n = 0) {
  const power = n > 0 ? Math.min(6, Math.floor(Math.log2(n) / 10)) : 0
  const value = n / 1024 ** power
  const t = Number(value.toFixed(power === 0 ? 0 : value >= 100 ? 1 : 2))
  return [number(t), units[power]]
}
export function bytes(n = 0) {
  return parts(n).join(" ")
}
export function size(n = 0) {
  const [value, unit] = parts(n)
  return `<span class="figure">${value}<small>${unit}</small></span>`
}
export function percent(n, total) {
  if (!n || !total) return "0%"
  const p = (n / total) * 100
  return p < 0.1 ? "<0.1%" : Number(p.toFixed(1)) + "%"
}
export function date(t, full = false) {
  if (!t) return "未知"
  const d = new Date(t * 1000)
  const pad = (n) => String(n).padStart(2, "0")
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}${full ? `  ${pad(d.getHours())}:${pad(d.getMinutes())}` : ""}`
}
export function ago(t) {
  if (!t) return "时间未知"
  const days = Math.max(0, Math.floor((Date.now() / 1000 - t) / 86400))
  if (days === 0) return "今天"
  if (days < 365) return days + " 天前"
  return Number((days / 365).toFixed(1)) + " 年前"
}
export function duration(ms) {
  if (ms < 1000) return Math.round(ms) + " 毫秒"
  if (ms < 60000) return (ms / 1000).toFixed(ms < 10000 ? 2 : 1) + " 秒"
  return Math.floor(ms / 60000) + " 分 " + Math.floor((ms / 1000) % 60) + " 秒"
}
export function clamp(n, a, b) {
  return Math.min(b, Math.max(a, n))
}
export function shorten(value, max = 48) {
  const s = String(value)
  return s.length > max ? s.slice(0, Math.ceil(max * 0.42)) + "…" + s.slice(-Math.floor(max * 0.54)) : s
}
export function safeName(value) {
  // Make bidi overrides and hidden line breaks visible in filenames.
  return escape(String(value).replace(/[\u0000-\u001f\u202a-\u202e\u2066-\u2069]/g, "�"))
}
const icons = {
  spark:
    '<path d="M10 3l2.4 6.6L19 12l-6.6 2.4L10 21l-2.4-6.6L1 12l6.6-2.4ZM19 2v6m-3-3h6M20 16v5m-2.5-2.5h5"/>',
  hide: '<rect x="3" y="4" rx="2" width="18" height="14"/><path d="M9 11l3 3 3-3M12 7v7M8 21h8"/>',
  dashboard:
    '<rect x="3" y="3" width="7" height="7" rx="2"/><rect x="14" y="3" width="7" height="7" rx="2"/><rect x="3" y="14" width="7" height="7" rx="2"/><rect x="14" y="14" width="7" height="7" rx="2"/>',
  chart: '<path d="M10 3a9 9 0 1 0 11 11H10Z"/><path d="M14 3a8 8 0 0 1 7 7h-7Z"/>',
  donut:
    '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="4.5"/><path d="M12 3v4.5M16.5 12H21M5.7 18.3l3.1-3.1"/>',
  sunburst:
    '<circle cx="12" cy="12" r="3"/><path d="M12 2v4m0 12v4m10-10h-4M6 12H2M19 5l-2 2M7 17l-2 2m14 0-2-2M7 7 5 5"/><circle cx="12" cy="12" r="6.5"/><circle cx="12" cy="12" r="10"/>',
  copy: '<rect x="8" y="8" width="12" height="13" rx="2.5"/><path d="M16 5a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2"/>',
  time: '<path d="M3 11a9 9 0 1 1 2.7 7.3M3 5v6h5"/><path d="M12 7v5l3 2"/>',
  clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
  tray: '<path d="m3 13 3-9h12l3 9v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/><path d="M3 13h5l1.5 3h5l1.5-3h5"/>',
  trash: '<path d="M3 6h18M9 6V3h6v3M5 6l1 13c.1 1 1 2 2 2h8c1 0 1.9-1 2-2l1-13M10 10v7m4-7v7"/>',
  settings:
    '<path d="M9 4 10 2h4l1 2 2 .9 2.1-.2L21 8l-1.4 2v4l1.4 2-1.9 3.3-2.1-.2-2 .9-1 2h-4l-1-2-2-.9-2.1.2L3 16l1.4-2v-4L3 8l1.9-3.3 2.1.2Z"/><circle cx="12" cy="12" r="3.4"/>',
  grid: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M13 4v16M13 11h8M7 16h6"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5m0-9v.5"/>',
  list: '<path d="M8 5h13M8 12h13M8 19h13M3 5h.4M3 12h.4M3 19h.4"/>',
  folder:
    '<path fill="currentColor" fill-opacity=".12" d="M3 18V6a2 2 0 0 1 2-2h5l2.5 3H19a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/><path d="M3 10h18"/>',
  folderAdd: '<path d="M13 20H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h5l2.5 3H19a2 2 0 0 1 2 2v3M18 14v8m-4-4h8"/>',
  drive:
    '<path d="m3 13 2.6-8a2 2 0 0 1 2-1.4h8.8a2 2 0 0 1 2 1.4l2.6 8"/><rect x="2.5" y="12" width="19" height="8" rx="2.5"/><path d="M6 16h.1m3.4 0h.1M15 16h3"/>',
  scan: '<path d="M3 8V5a2 2 0 0 1 2-2h3m8 0h3a2 2 0 0 1 2 2v3m0 8v3a2 2 0 0 1-2 2h-3m-8 0H5a2 2 0 0 1-2-2v-3M2 12h20"/>',
  play: '<path d="M6 4v16l14-8Z" fill="currentColor"/>',
  pause: '<path d="M8 5v14m8-14v14" stroke-width="3.6"/>',
  stop: '<rect x="5.5" y="5.5" width="13" height="13" rx="2.5" fill="currentColor"/>',
  refresh: '<path d="M20 8a8.5 8.5 0 0 0-14-2L3 9m0 0V3m0 6h6M4 16a8.5 8.5 0 0 0 14 2l3-3m0 0v6m0-6h-6"/>',
  up: '<path d="m6 10 6-6 6 6M12 4v16"/>',
  back: '<path d="m10 6-6 6 6 6M4 12h16"/>',
  arrow: '<path d="m14 6 6 6-6 6M20 12H4"/>',
  right: '<path d="m9 5 7 7-7 7"/>',
  down: '<path d="m5 9 7 7 7-7"/>',
  left: '<path d="m15 5-7 7 7 7"/>',
  add: '<path d="M5 12h14M12 5v14"/>',
  remove: '<path d="M5 12h14"/>',
  x: '<path d="M6 6l12 12M6 18 18 6"/>',
  check: '<path d="m4 12 5 5L20 6"/>',
  file: '<path d="M5 4v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V9l-6-6H6a1 1 0 0 0-1 1Zm8-1v6h6"/>',
  text: '<path d="M5 4v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V9l-6-6H6a1 1 0 0 0-1 1Zm8-1v6h6m-10 4h6m-6 4h4"/>',
  photo:
    '<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="8" cy="9" r="1.5"/><path d="m21 14-5-5-11 11"/>',
  video: '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="m10 8 6 4-6 4Z"/>',
  audio:
    '<path d="M9 17V5l11-2v12M9 9l11-2"/><ellipse cx="6" cy="17" rx="3" ry="2.5"/><ellipse cx="17" cy="15" rx="3" ry="2.5"/>',
  archive:
    '<rect x="3" y="3" width="18" height="5" rx="1"/><path d="M5 8v11a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8m-9 4h4"/>',
  lock: '<rect x="5" y="10" width="14" height="11" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3m-4 5v2"/>',
  shield: '<path d="M12 2 4 5v7c0 5 5 8 8 10 3-2 8-5 8-10V5Z"/><path d="m8.5 12 2.5 2.5 5-5"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 1v3m0 16v3M1 12h3m16 0h3M4.5 4.5l2 2m11 11 2 2m0-15-2 2m-11 11-2 2"/>',
  moon: '<path d="M20.5 14A9.2 9.2 0 0 1 10 3.4 9 9 0 1 0 20.5 14Z"/>',
  search: '<circle cx="10.5" cy="10.5" r="7"/><path d="m16 16 5 5"/>',
  sort: '<path d="M4 6h11M4 11h8M4 16h5m9-8v12m-3-3 3 3 3-3"/>',
  open: '<path d="M14 4h6v6m0-6L10 14m0-9H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-4"/>',
  more: '<circle cx="5" cy="12" r="1" fill="currentColor"/><circle cx="12" cy="12" r="1" fill="currentColor"/><circle cx="19" cy="12" r="1" fill="currentColor"/>',
  warning:
    '<path d="M10.3 4.5a2 2 0 0 1 3.4 0l8 13.5A2 2 0 0 1 20 21H4a2 2 0 0 1-1.7-3Z"/><path d="M12 9v4m0 3v.2"/>',
}
export function icon(name, width = 18) {
  return `<svg class="glyph" aria-hidden="true" width="${width}" height="${width}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${icons[name] || icons.file}</svg>`
}
export function fileIcon(row) {
  if (row.dir) return "folder"
  const e = row.name.split(".").at(-1).toLowerCase()
  if (/^(jpg|jpeg|webp|png|gif|bmp|avif|heic|raw|svg)$/.test(e)) return "photo"
  if (/^(mov|mp4|avi|mkv|mpg|webm|m4v)$/.test(e)) return "video"
  if (/^(mp3|wav|flac|ogg|m4a)$/.test(e)) return "audio"
  if (/^(gz|xz|zip|rar|7z|tar|iso|dmg)$/.test(e)) return "archive"
  if (/^(docx?|pdf|txt|log|md|json|csv|rs|html|xlsx?|pptx?)$/.test(e)) return "text"
  return "file"
}
export const action = (name, attrs = "") => `data-action="${name}" ${attrs}`
export function button(name, label, shape, style = "", attrs = "") {
  return `<button type="button" ${action(name, attrs)} class="btn ${style}">${shape ? icon(shape, 17) : ""}${escape(label)}</button>`
}
export function iconButton(name, shape, label, attrs = "", extra = "") {
  return `<button type="button" ${action(name, attrs)} class="icon ${extra}" title="${escape(label)}" aria-label="${escape(label)}">${icon(shape, 17)}</button>`
}
export function select(id, label, items, current, cls = "") {
  return `<label class="select ${cls}" title="${escape(label)}"><select id="${id}" aria-label="${escape(label)}">${items
    .map(
      ([k, v]) =>
        `<option value="${escape(k)}"${String(current) === String(k) ? " selected" : ""}>${escape(v)}</option>`,
    )
    .join("")}</select>${icon("down", 14)}</label>`
}
export const palette = [
  "#92a8ff",
  "#55d3b6",
  "#efb878",
  "#c198f4",
  "#ed8eaa",
  "#6abfe5",
  "#a4d181",
  "#da8e76",
  "#8c92dc",
  "#70cfcf",
  "#eaca75",
  "#be9cd0",
]
export const color = (i) => palette[(i + palette.length) % palette.length]
