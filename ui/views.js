import {
  action,
  ago,
  bytes,
  button,
  clamp,
  color,
  date,
  duration,
  escape as esc,
  fileIcon,
  icon,
  iconButton as ib,
  number,
  percent,
  safeName as name,
  select,
  shorten,
  size,
} from "./common.js"

const tabs = [
  ["home", "dashboard", "磁盘概览"],
  ["map", "chart", "空间分析"],
  ["copies", "copy", "重复文件"],
  ["idle", "time", "闲置大文件"],
  ["tray", "tray", "清理清单"],
]
export const titleFor = (page) => tabs.find((t) => t[0] === page)?.[2] || "搜索结果"
export const attr = (v) => `data-value="${esc(v)}"`
const disabled = (cond) => (cond ? "disabled" : "")
const checked = (cond) => (cond ? " checked" : "")
export const rootName = (s) =>
  s.snapshot?.roots.length > 1 ? `${s.snapshot.roots.length} 个位置` : s.snapshot?.roots[0] || ""
const active = (s) => disabled(s.job)
const defaults = [
  ["size", "从大到小"],
  ["name", "按名称"],
  ["modified", "最早修改"],
  ["accessed", "最早访问"],
]
const modes = [
  ["sunburst", "旭日图"],
  ["donut", "环形图"],
  ["grid", "矩形树图"],
  ["list", "列表"],
]
export function nav(s) {
  return tabs
    .map(
      ([id, glyph, label], i) => `${i === 4 ? '<div class="nav-line"></div>' : ""}
    <button ${action("nav", attr(id))} class="nav-btn" ${s.page === id ? 'aria-current="page"' : ""}>
    ${icon(glyph, 19)}<span>${label}</span>${id === "tray" ? `<span class="badge ${s.selected.size ? "lit" : ""}" id="nav-count">${number(s.selected.size)}</span>` : ""}
    </button>`,
    )
    .join("")
}
export function scope(s) {
  const snap = s.snapshot
  if (!snap) return `<div class="local-note">${icon("shield", 17)}<span>本地扫描</span></div>`
  const path = name(rootName(s))
  return `<div class="subhead">当前范围</div>
    <button class="scope-button" ${action("nav", attr("map"))} title="${path}">
      ${icon(snap.roots.length > 1 ? "drive" : "folder", 18)}<bdi class="cut">${path}</bdi>${icon("right", 14)}
    </button>
    <button class="scope-info" data-action="report">${number(snap.stats.files)} 个文件 · ${duration(snap.stats.elapsedMs)} ${icon("info", 13)}</button>`
}
export function header(s) {
  const scope = s.snapshot && s.page !== "home"
  const path = name(rootName(s))
  const small = scope
    ? `<button class="head-scope" data-action="report" title="${path}">${icon("folder", 15)}<bdi class="cut">${path}</bdi>${icon("info", 14)}</button>`
    : ""
  const search = scope ? ib("global-search", "search", "搜索全部文件 (Ctrl+F)") : ""
  const pick = button("pick", "选择文件夹", "folderAdd", "", active(s))
  const extra =
    s.page === "home"
      ? button("scan-all", "扫描全部", "scan", "primary", disabled(!s.drives.length || s.job))
      : scope
        ? button("rescan", "重新扫描", "refresh", "", active(s))
        : ""
  return `<div class="head-title"><h1>${titleFor(s.page)}</h1>${small}</div>
    <div class="head-tools">${search}${pick}${extra}</div>`
}
export function driveLabel(d) {
  const key = d.key.replace(/[\\/]$/, "") || "/"
  return d.name === key ? key : `${d.name}  ${key}`
}
export function driveChart(s) {
  return {
    value: s.drives.reduce((sum, d) => sum + d.total - d.available, 0),
    total: s.drives.reduce((sum, d) => sum + d.total, 0),
    children: s.drives.map((d, i) => ({
      id: i,
      total: d.total,
      value: d.total - d.available,
      name: driveLabel(d),
      shade: color(i),
    })),
  }
}
export function driveRows(s) {
  if (s.loading) return `<div class="loading">${spinner()} 正在读取磁盘</div>`
  if (!s.drives.length)
    return `<div class="empty">${icon("drive", 32)}<h3>未检测到可用磁盘</h3><p>${esc(s.driveError || "可以直接选择文件夹分析。")}</p>${button("pick", "选择文件夹", "folderAdd")}</div>`
  return s.drives
    .map((d, i) => {
      const used = d.total - d.available,
        usage = (used / d.total) * 100
      const label = driveLabel(d)
      return `<button class="drive-row" ${action("drive", attr(i))} style="--tone:${color(i)}" data-link="${i}" ${active(s)} title="扫描 ${esc(label)}">
      <div class="drive-top">
        <span class="drive-icon">${icon("drive", 21)}</span>
        <span class="drive-label"><strong class="cut">${esc(label)}</strong><small>${[d.kind, d.fs, d.readOnly ? "只读" : ""].filter(Boolean).map(esc).join(" · ") || "磁盘"}</small></span>
        <span class="ratio">${percent(used, d.total)}</span>${icon("right", 17)}
      </div>
      <div class="meter"><i style="--fill:${usage}%"></i></div>
      <div class="drive-footer"><span>已用 <b>${bytes(used)}</b></span><span>可用 <b>${bytes(d.available)}</b></span></div>
    </button>`
    })
    .join("")
}
export function overview(s) {
  const info = driveChart(s)
  const used = percent(info.value, info.total)
  const last = s.snapshot
  return `<div class="dashboard">
    <div class="panel summary">
      <div class="summary-left">
        <div class="chart-host" id="chart"></div>
        <div class="overall-foot"><span>已用 ${esc(used)}</span><i></i><span>可用 ${bytes(info.total - info.value)}</span></div>
      </div>
      <div class="overview-list">
        <div class="bar-title"><h2>存储设备 <span class="small-count">${s.drives.length}</span></h2>
        ${ib("refresh-drives", "refresh", "刷新磁盘", active(s))}</div>
        <div class="drive-list">${driveRows(s)}</div>
        <div class="panel-hint">${icon("scan", 15)} 点击磁盘开始分析</div>
      </div>
    </div>
    ${last ? `<button class="resume panel" ${action("nav", attr("map"))}>${icon("chart")}<strong>继续查看</strong><bdi class="cut">${name(rootName(s))}</bdi><span>${number(last.stats.files)} 个文件</span>${icon("right")}</button>` : ""}
    <div class="quick">
      <button class="panel quick-btn" ${action("nav", attr("copies"))}>
        <span class="quick-icon">${icon("copy", 24)}</span>
        <span><strong>重复文件</strong><small>${last?.duplicates ? `${number(last.duplicates.groups)} 组重复 · 多余副本 ${bytes(last.duplicates.extraBytes)}` : "找出内容相同的多余副本"}</small></span>${icon("arrow", 19)}
      </button>
      <button class="panel quick-btn idle" ${action("nav", attr("idle"))}>
        <span class="quick-icon">${icon("time", 24)}</span>
        <span><strong>闲置大文件</strong><small>按时间和大小筛选文件与目录</small></span>${icon("arrow", 19)}
      </button>
    </div>
  </div>`
}
export const spinner = () => '<span class="spinner" aria-hidden="true"></span>'
export function empty(glyph, title, description, actions = "") {
  return `<div class="empty"><span class="empty-icon">${icon(glyph, 30)}</span><h2>${esc(title)}</h2><p>${esc(description)}</p>${actions ? `<div class="actions">${actions}</div>` : ""}</div>`
}
export function needScan(s) {
  const copy = s.page === "copies",
    idle = s.page === "idle"
  const text = copy
    ? "在选定范围内按内容查重。可同时选择多个文件夹和磁盘。"
    : idle
      ? "先取回文件大小和时间，再筛选长时间未变动的文件与目录。"
      : "选择一个位置，扫描后可以逐层查看空间分布。"
  return `<div class="panel location-panel"><div class="location-intro">${icon(copy ? "copy" : idle ? "time" : "chart", 34)}
      <h2>选择扫描范围</h2><p>${text}</p>
      ${copy ? copyLimit(s) : ""}
      <div class="actions">${button("pick", "选择文件夹", "folderAdd", "primary", active(s))}${button("scan-all", "扫描全部", "scan", "", disabled(s.job || !s.drives.length))}</div>
    </div><div class="start-drives"><h3>本机磁盘</h3><div class="drive-list">${driveRows(s)}</div></div></div>`
}
const messages = {
  walking: "正在扫描",
  indexing: "汇总目录",
  grouping: "按大小分组",
  sampling: "抽样筛选",
  hashing: "核对完整内容",
  checking: "清理前校验",
  recycling: "移入回收站",
}
export function activity(job) {
  const p = job.progress
  const label = p.cancelling ? "正在停止" : p.paused ? "已暂停" : messages[p.activity] || "正在处理"
  const progress = p.total ? clamp((p.done / p.total) * 100, 0, 100) : null
  const metrics =
    job.kind === "scan"
      ? `${number(p.files)} 个文件 · ${bytes(p.bytes)}`
      : `${p.total ? number(p.done) + " / " + number(p.total) + " 项" : ""}${p.readBytes ? "　已读取 " + bytes(p.readBytes) : ""}`
  return `<div class="progress-line ${p.paused ? "still" : ""}"><div class="activity-lead">${p.paused ? icon("pause") : spinner()}<b>${label}</b></div>
    <span class="job-metrics">${metrics}</span><bdi class="cut current" title="${name(p.current)}">${name(shorten(p.current, 58))}</bdi>
    <span class="elapsed">${duration(p.elapsedMs)}</span></div>
    <div class="job-actions">${job.kind !== "cleanup" ? ib(p.paused ? "resume" : "pause", p.paused ? "play" : "pause", p.paused ? "继续" : "暂停", disabled(p.cancelling)) : ""}${ib("cancel", "stop", "停止任务", disabled(p.cancelling))}</div>
    <div class="load-line ${progress === null ? "pulse" : ""} ${p.paused ? "still" : ""}"><i style="width:${progress ?? 29}%"></i></div>`
}
export function scanView(p) {
  const rows = p.buckets || []
  return `<div class="panel live-panel"><div class="scan-art"><div class="scan-circle"><span>已发现</span>${size(p.bytes)}<small>${number(p.folders)} 个文件夹</small></div></div>
    <div class="bounds"><h2>空间分布</h2><div class="live-rows">${rows.length ? rows.map(([n, b], i) => `<div class="live-row" style="--tone:${color(i)}"><div><bdi class="cut">${name(n)}</bdi><strong>${bytes(b)}</strong></div><div class="meter"><i style="--fill:${(100 * b) / rows[0][1]}%"></i></div></div>`).join("") : "<p>正在读取第一个目录…</p>"}</div>
    <span class="muted">扫描期间，目录大小会随进度更新。</span></div></div>`
}
export function pagination(offset, total, limit, actionName = "page") {
  if (!total) return ""
  return `<div class="pages"><span>${number(offset + 1)} – ${number(Math.min(total, offset + limit))} / ${number(total)}</span>
    <div>${ib(actionName, "left", "上一页", attr(Math.max(0, offset - limit)) + " " + disabled(offset <= 0))}${ib(actionName, "right", "下一页", attr(offset + limit) + " " + disabled(offset + limit >= total))}</div></div>`
}
export function rowToggle(s, row, extra = "") {
  if (row.locked)
    return `<span class="lock-tag" title="${esc(row.locked)}" aria-label="${esc(row.locked)}">${icon("lock", 15)}</span>`
  const on = s.selected.has(row.id)
  const text = on ? "从清单移除" : "加入清理清单"
  return `<button class="toggle-item ${extra} ${on ? "chosen" : ""}" ${action("toggle", attr(row.id))} title="${text}" aria-label="${text} ${name(row.name)}" aria-pressed="${on}">${icon(on ? "check" : "add", 15)}</button>`
}
function bySort(s) {
  const conf = s.page === "map" ? s.map : s[s.page]
  return select("sort", "排序", defaults, conf.sort, "compact")
}
export const searchField = (s, placeholder = "搜索名称") =>
  `<label class="search">${icon("search", 16)}<input id="search" type="search" placeholder="${placeholder}" aria-label="${placeholder}" value="${esc(s[s.page].text)}" autocomplete="off" spellcheck="false"></label>`
export function mapFrame(s, view) {
  const mode = s.map.mode
  const parent = view.crumbs.length > 1
  const crumbs = view.crumbs
    .map(
      (r, i) =>
        `${i ? icon("right", 13) : ""}<button class="crumb cut" ${action("folder", attr(r.id))} title="${name(r.name)}">${name(r.name)}</button>`,
    )
    .join("")
  const controls = modes.map(([v, t]) => ib("mode", v, t, attr(v) + ` aria-pressed="${mode === v}"`)).join("")
  const issues = s.snapshot.stats.errors + s.snapshot.stats.skipped
  return `<div class="map-panel panel ${mode === "list" ? "list-only" : ""}">
      <div class="map-tools">
        ${ib("up", "up", "上一级 (Alt+↑)", disabled(!parent))}<div class="crumbs">${crumbs}</div>
        <div class="segmented">${controls}</div>
        ${select(
          "space",
          "空间统计口径",
          [
            ["logical", "文件大小"],
            ["allocated", "占用空间"],
          ],
          s.space,
          "compact",
        )}
      </div>
      <div class="map-layout">
        ${
          mode === "list"
            ? ""
            : `<div class="visual">
            <div class="chart-host" id="chart"></div>
            <div class="map-hint">${mode === "grid" ? "方块面积代表大小" : "悬停查看占比"}<span>·</span>点击目录展开</div>
          </div>`
        }
        <div class="map-rows">
          <div class="list-tools">${searchField(s, "筛选当前目录")}${bySort(s)}</div>
          <div id="results" class="result-zone"><div class="loading">${spinner()}</div></div>
        </div>
      </div>
      <div class="map-footer">
        <span class="cut">${icon("folder", 15)}${number(view.folder.children)} 项 <i></i>${bytes(view.chart.value)}</span>
        ${issues ? `<button class="warn-link" data-action="report">${icon("info", 14)}${number(issues)} 项未计入</button>` : `<button data-action="report">${icon("info", 14)}扫描报告</button>`}
        ${view.folder.id === 0 ? "" : button("reveal", "在文件管理器中查看", "open", "plain", attr(view.folder.id))}
      </div>
    </div>`
}
export function mapRows(s, page, view, limit) {
  const colors = new Map((view.chart.children || []).map((c, i) => [c.id, color(i)]))
  const rows = page.items
    .map((r) => {
      const raw = s.space === "logical" ? r.size : r.allocated
      const v = r.alias ? 0 : raw
      const tone = colors.get(r.id) || "#8791a5"
      const fraction = clamp((v * 100) / Math.max(1, view.chart.value), 0, 100)
      return `<div class="entry map-entry" data-link="${r.id}" data-row="${r.id}" style="--tone:${tone}">
       <button class="entry-main" ${action(r.dir ? "folder" : "details", attr(r.id))} title="${name(r.name)}">
        <span class="file-glyph">${icon(fileIcon(r), 19)}</span>
        <span class="entry-base"><bdi class="cut">${name(r.name)}</bdi>
          <span class="barline"><span style="width:${fraction}%"></span></span>
        </span>
        <small class="file-kind">${r.dir ? number(r.children) + " 项" : "文件"}</small>
        <small class="entry-time">${date(r.modified)}</small>
        <small class="entry-percent">${r.alias ? "硬链接" : esc(percent(v, view.chart.value))}</small>
        <span class="entry-size">${bytes(v)}</span>
        <span class="entry-guide">${r.dir ? icon("right", 13) : ""}</span>
       </button>
       ${rowToggle(s, r)}
    </div>`
    })
    .join("")
  return `<div class="scroll-list">${rows || empty("folder", s.map.text ? "没有匹配的项目" : view.folder.partial ? "未能读取完整目录" : "此目录为空", s.map.text ? "换个名称试试。" : view.folder.partial ? "扫描报告中有更多信息。" : "返回上一级查看其他目录。")}</div>${pagination(page.offset, page.total, limit)}`
}

const kindSelect = (key) =>
  select(
    "kind",
    "项目类型",
    [
      ["all", "全部类型"],
      ["file", "仅文件"],
      ["folder", "仅目录"],
    ],
    key,
  )
export function idleHint(f) {
  if (!f.days) return "当前只按大小和其他筛选条件显示，未限制闲置天数。"
  const basis =
    f.time === "modified"
      ? "目录按自身及后代的最近修改时间判断。未修改不代表未使用。"
      : "以访问和修改时间中较新的一项为准。部分系统不会及时记录访问时间。"
  return basis + " 已排除扫描不完整的目录。"
}
export function filterFrame(s) {
  const idle = s.page === "idle",
    f = s[s.page]
  const numbers = idle
    ? `<div class="filters">
    <label class="measure"><span>至少</span><input id="min-size" aria-label="最小文件大小" type="number" min="0" max="100000000" step="1" value="${f.mb}"><span>MiB</span></label>
    <label class="measure"><input aria-label="闲置天数" id="days" type="number" min="0" max="36500" value="${f.days}"><span>天</span></label>
    ${select(
      "time-field",
      "闲置判断",
      [
        ["modified", "未修改"],
        ["lastUse", "未访问且未修改"],
      ],
      f.time,
    )}
    ${kindSelect(f.kind)}
    <label class="check"><input type="checkbox" id="eligible"${checked(f.onlyEligible)}>可清理</label>
    <button class="reset" data-action="reset">重置</button>
  </div>`
    : ""
  return `<div class="panel results-panel">
    ${numbers}
    <div class="result-head">
      ${searchField(s, idle ? "筛选名称" : "搜索全部文件和目录")}
      ${idle ? "" : kindSelect(f.kind)}
      <label class="extension">.<input type="text" id="ext" placeholder="扩展名" aria-label="扩展名" value="${esc(f.extension)}" maxlength="20"></label>
      ${bySort(s)}
      <span id="result-count" class="muted"></span>
    </div>
    ${idle ? `<div class="explanation">${icon("info", 15)}<span id="idle-hint">${idleHint(f)}</span></div>` : ""}
    <div class="result-zone" id="results"><div class="loading">${spinner()}</div></div>
  </div>`
}
function fileBadge(r) {
  return `<span class="file-badge ${fileIcon(r)}">${icon(fileIcon(r), 19)}</span>`
}
export function fileLine(s, r, kind = "normal", keep = false) {
  const idle = s.page === "idle"
  const t = idle && s.idle.time === "lastUse" ? Math.max(r.modified, r.accessed) : r.modified
  const canEnter = r.dir && kind !== "tray"
  return `<div class="entry file-entry ${keep ? "keep" : ""}" data-row="${r.id}">
    <button class="entry-main" ${action(canEnter ? "folder" : "details", attr(r.id))} title="${name(r.path)}">
      ${fileBadge(r)}
      <div class="grow"><div class="file-title"><bdi class="cut">${name(r.name)}</bdi>
      ${keep ? '<span class="tag good">建议保留</span>' : ""}${r.partial ? '<span class="tag">不完整</span>' : ""}
      ${r.dir ? icon("right", 13) : ""}</div>
      <bdi class="path cut">${name(r.path)}</bdi></div>
      <span class="col-time" title="${date(t, true)}">${idle ? ago(t) : date(t)}</span>
      ${kind === "dupe" ? "" : `<span class="col-bytes">${bytes(r.size)}</span>`}
    </button>
    ${ib("details", "more", "查看详情", attr(r.id))}${rowToggle(s, r)}
  </div>`
}
export function filteredRows(s, page, limit) {
  const rows = page.items.map((r) => fileLine(s, r)).join("")
  const actions = s.page === "idle" ? button("all-large", "查看所有大项", "list") : ""
  const title = s.page === "idle" ? "没有符合条件的闲置项目" : "没有匹配的项目"
  return `<div class="scroll-list">${rows || empty("search", title, "试试缩小文件大小或放宽筛选条件。", actions)}</div>${pagination(page.offset, page.total, limit)}`
}
export function copyLimit(s) {
  return select(
    "minimum",
    "查重最小文件大小",
    [
      [0, "所有非空文件"],
      [65536, "至少 64 KiB"],
      [1048576, "至少 1 MiB"],
      [10485760, "至少 10 MiB"],
      [104857600, "至少 100 MiB"],
    ],
    s.copies.minimum,
  )
}
export function copyFrame(s) {
  const d = s.snapshot.duplicates
  const running = s.job?.kind === "duplicates"
  const run = button(
    "find-duplicates",
    running ? "查找中" : d ? "重新查找" : "开始查重",
    "scan",
    "primary",
    active(s),
  )
  if (!d)
    return `<div class="panel empty-copy">
    ${empty("copy", running ? "正在比对文件内容" : "查找重复文件", running ? "可以切换到空间分析继续浏览。" : "只读取大小相同的候选文件。硬链接不会重复计入。")}
    <div class="actions">${copyLimit(s)}${run}</div>
    <div class="subnote">${number(s.snapshot.stats.files)} 个文件 · ${bytes(s.snapshot.size)} · ${name(shorten(rootName(s), 45))}</div>
  </div>`
  return `<div class="panel results-panel">
    <div class="duplicate-head">
      <div><div class="metric-label">多余副本大小</div>${size(d.extraBytes)}</div>
      <div><strong>${number(d.groups)} 组重复</strong><small>${number(d.extraFiles)} 份多余副本</small></div>
      <div class="filler"></div>${copyLimit(s)}${run}
    </div>
    <div class="group-tools">
      <span class="muted">已查找 ${d.minimum ? "≥ " + bytes(d.minimum) : "全部非空文件"} · ${duration(d.elapsedMs)}${d.skipped ? " · 跳过 " + number(d.skipped) + " 个文件" : ""}</span>
      ${select(
        "keep",
        "建议保留",
        [
          ["newest", "保留最新"],
          ["oldest", "保留最早"],
        ],
        s.copies.policy,
        "compact",
      )}
      ${button("suggest", "选择多余副本", "check", "subtle", disabled(!d.extraFiles || s.job))}
    </div>
    <div class="result-zone" id="results"><div class="loading">${spinner()}</div></div>
  </div>`
}
export function groupRows(s, g) {
  const all = g.members.items
  const rows = all.map((r, i) => fileLine(s, r, "dupe", i === 0)).join("")
  const more = g.members.total - all.length
  return `<section class="group" id="group-${g.id}">
      <div class="group-title">${icon("copy", 16)}<strong>${number(g.members.total)} 份 · 每份 ${bytes(g.size)}</strong>
        <span>多余 ${bytes(g.extraBytes)}</span>
        <button class="ask-group" ${action("ai-group", attr(g.id))} ${active(s)}>${icon("spark", 14)} 询问 AI</button>
        <button ${action("suggest", attr(g.id))} ${active(s)} ${disabled(!g.extraBytes)}>选择本组副本</button>
      </div>
      ${rows}
      ${more ? `<button class="more-members" ${action("more-members", attr(g.id))}>再显示 ${Math.min(64, more)} 份 ${icon("down", 14)}</button>` : ""}
    </section>`
}
export function copyGroups(s, page, limit) {
  const rows = page.groups.map((g) => groupRows(s, g)).join("")
  return `<div class="scroll-list">${rows || empty("check", "未发现重复文件", "可以调低最小文件大小，或选择其他文件夹再试。")}</div>${pagination(s.copies.offset, page.total, limit)}`
}
export function tray(s, review, items, error, limit) {
  if (!s.selected.size)
    return `<div class="panel fill">${empty("tray", "清理清单是空的", "点击文件旁的加号，或从重复文件中选择多余副本。", button("nav", "浏览文件", "folder", "", attr("map")) + button("nav", "查找重复文件", "copy", "primary", attr("copies")))}</div>`
  const count = review ? review.ids.length : s.selected.size
  const hidden = s.selected.size - count
  return `<div class="panel results-panel">
    <div class="duplicate-head">
      <div><div class="metric-label">已选项目大小</div>${review ? size(review.bytes) : "<strong>待核对</strong>"}</div>
      <div><strong>${number(count)} 项</strong><small>${hidden ? `已合并 ${number(hidden)} 个下级项目` : "等待确认"}</small></div>
      <div class="filler"></div>${button("clear-selection", "清空清单", "x", "plain", active(s))}
      ${button("confirm", "移入回收站", "trash", "danger", disabled(!review || s.job))}
    </div>
    ${error ? `<div class="explanation warning">${icon("warning", 17)}${esc(error)}</div>` : `<div class="explanation">${icon("shield", 16)}${review.duplicateChecks ? "将逐字节复核 " + number(review.duplicateChecks) + " 份副本。" : ""}移入回收站后，空间通常要等清空回收站才会释放。</div>`}
    <div class="result-zone"><div class="scroll-list">${items.map((r) => fileLine(s, r, "tray")).join("")}</div>
      ${pagination(s.tray.offset, count, limit)}</div>
    </div>`
}
