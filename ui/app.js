import { Chart } from "./chart.js"
import { bytes, clamp, escape as esc, icon, number } from "./common.js"
import * as v from "./views.js"
import * as dialogs from "./dialogs.js"
import * as assistant from "./assistant.js"
import { dismiss } from "./context-menu.js"

const $ = (selector) => document.querySelector(selector)
const root = $("#page")
const invoke = (cmd, args = {}) => {
  if (!window.__TAURI__?.core) return Promise.reject(new Error("请从 LumaDisk 桌面应用打开"))
  return window.__TAURI__.core.invoke(cmd, args)
}
const pref = (key, fallback) => {
  try {
    return localStorage.getItem("luma." + key) ?? fallback
  } catch {
    return fallback
  }
}
const save = (key, value) => {
  try {
    localStorage.setItem("luma." + key, String(value))
  } catch {
    /* Preferences are optional. */
  }
}
const defaults = () => ({ text: "", sort: "size", offset: 0, kind: "all", extension: "" })
const idleDefaults = () => ({ ...defaults(), days: 180, mb: 500, time: "modified", onlyEligible: true })
const s = {
  page: "home",
  drives: [],
  loading: true,
  driveError: "",
  snapshot: null,
  job: null,
  selected: new Set(),
  map: { ...defaults(), folder: 0, mode: pref("mode", "sunburst") },
  idle: idleDefaults(),
  search: defaults(),
  copies: { minimum: Number(pref("minimum", 1048576)), policy: "newest", offset: 0 },
  tray: { offset: 0 },
  theme: pref("theme", "dark"),
  motion: pref("motion", "on"),
  workers: Number(pref("workers", 0)),
  space: pref("space", "logical"),
  toTray: pref("close", "exit") === "tray",
  hasTray: false,
  now: 0,
}
let chart, view, review, pollTimer, searchTimer, toastTimer, pendingScan, copyPage
let epoch = 0,
  rowEpoch = 0,
  pollSeq = 0,
  last = 0,
  nextPage = null,
  launching = false
const limit = 80,
  groupLimit = 12

function notify(message, error = false, ms = 3200) {
  const box = $("#notification")
  clearTimeout(toastTimer)
  box.innerHTML = icon(error ? "warning" : "check", 17) + `<span>${esc(message)}</span>`
  box.className = error ? "error" : ""
  box.hidden = false
  toastTimer = setTimeout(() => (box.hidden = true), ms)
}
function fail(e) {
  console.error(e)
  notify(e?.message || String(e), true, 6500)
}
function launch(operation) {
  Promise.resolve().then(operation).catch(fail)
}
let previousPolicy = ""
async function syncWindow(force = false) {
  const pending = s.selected.size > 0
  const key = String(s.toTray) + pending
  if (!force && previousPolicy === key) return
  previousPolicy = key
  s.hasTray = await invoke("window_policy", { pending, toTray: s.toTray })
}
function updateTheme() {
  const mode =
    s.theme === "system" ? (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark") : s.theme
  document.documentElement.dataset.theme = mode
  document.documentElement.dataset.motion = s.motion
  $("#theme").innerHTML = icon(mode === "dark" ? "sun" : "moon", 18)
  $("#theme").title = mode === "dark" ? "切换浅色" : "切换深色"
  $("#theme").setAttribute("aria-label", $("#theme").title)
  chart?.refreshColors()
  launch(() => invoke("window_theme", { mode: s.theme }))
}
function chrome() {
  $("#nav").innerHTML = v.nav(s)
  $("#assistant").innerHTML = icon("spark", 19) + "<span>AI 助手</span>"
  launch(syncWindow)
  $("#scope").innerHTML = v.scope(s)
  $("#header").innerHTML = v.header(s)
  $("#preferences").innerHTML = icon("settings", 18) + "偏好设置"
  const cur = $(".nav-btn[aria-current]")
  if (cur) $("#nav").style.setProperty("--nav-top", cur.offsetTop + "px")
}
function highlight(id) {
  root.querySelector(".highlight")?.classList.remove("highlight")
  if (id != null) root.querySelector(`[data-link="${id}"]`)?.classList.add("highlight")
}
function startChart(data, mode, up, previous) {
  if (!$("#chart")) return
  chart = new Chart($("#chart"), data, mode, {
    home: !up,
    up: up ? goUp : null,
    hover: highlight,
    previous,
    activate: (part) =>
      launch(async () => {
        if (mode === "drives") {
          if (!part.rest && !s.job) await choose("drive", part.id)
        } else if (part.rest) {
          openFolder(part.id)
          s.map.mode = "list"
          await render()
        } else if (part.dir) {
          openFolder(part.id)
          await render()
        } else await details(part.id)
      }),
  })
}
function openFolder(id) {
  s.map.folder = id
  s.map.text = ""
  s.map.offset = 0
  s.page = "map"
}
function goUp() {
  if (s.page === "map" && view?.crumbs.length > 1) {
    openFolder(view.crumbs.at(-2).id)
    launch(render)
  }
}
async function render() {
  dismiss()
  const current = ++epoch
  rowEpoch++
  clearTimeout(searchTimer)
  const previous =
    chart?.generation === s.snapshot?.generation && chart?.mode !== "drives" ? chart?.root : null
  chart?.dispose()
  chart = null
  review = null
  view = null
  chrome()
  root.dataset.page = s.page
  root.scrollTop = 0
  const moving = s.job?.kind === "scan" && !s.snapshot && s.page !== "home"
  if (moving) {
    root.innerHTML = v.scanView(s.job.progress)
    return
  }
  if (s.page === "home") {
    root.innerHTML = v.overview(s)
    startChart(v.driveChart(s), "drives", false)
    return
  }
  if (!s.snapshot) {
    root.innerHTML = s.page === "tray" ? v.tray(s, null, [], "", limit) : v.needScan(s)
    return
  }
  const gen = s.snapshot.generation
  if (s.page === "map") {
    const data = await invoke("folder", { generation: gen, id: s.map.folder, space: s.space })
    if (epoch !== current) return
    view = data
    root.innerHTML = v.mapFrame(s, view)
    startChart(view.chart, s.map.mode, view.crumbs.length > 1, previous)
    if (chart) chart.generation = gen
    const path = $(".crumbs")
    path.scrollLeft = path.scrollWidth
    await loadRows()
  } else if (s.page === "idle" || s.page === "search") {
    root.innerHTML = v.filterFrame(s)
    if (s.page === "search") $("#search").focus()
    await loadRows()
  } else if (s.page === "copies") {
    root.innerHTML = v.copyFrame(s)
    if (s.snapshot.duplicates) await loadRows()
  } else if (s.page === "tray") {
    await loadTray(current)
  }
}
function query() {
  const f = s[s.page]
  const idle = s.page === "idle",
    map = s.page === "map"
  return {
    text: f.text,
    sort: f.sort,
    ascending: f.sort !== "size",
    kind: f.kind,
    extension: f.extension,
    space: map ? s.space : "logical",
    folder: map ? s.map.folder : null,
    minBytes: idle ? Math.round(f.mb * 1048576) : 0,
    before: idle && f.days ? Math.max(1, s.now - f.days * 86400) : 0,
    time: idle ? f.time : "modified",
    onlyEligible: idle && f.onlyEligible,
  }
}
async function loadRows() {
  const results = $("#results")
  if (!results || !s.snapshot) return
  const n = ++rowEpoch,
    gen = s.snapshot.generation
  const f = s[s.page]
  const copy = s.page === "copies"
  const answer = await invoke(copy ? "groups" : "entries", {
    generation: gen,
    offset: f.offset,
    limit: copy ? groupLimit : limit,
    ...(copy ? { oldest: s.copies.policy === "oldest" } : { query: query() }),
  })
  if (n !== rowEpoch || !results.isConnected) return
  if (s.page === "map") {
    results.innerHTML = v.mapRows(s, answer, view, limit)
  } else if (copy) {
    copyPage = answer
    results.innerHTML = v.copyGroups(s, answer, groupLimit)
  } else {
    $("#result-count").textContent = number(answer.total) + " 项"
    if (s.page === "idle") $("#idle-hint").textContent = v.idleHint(s.idle)
    results.innerHTML = v.filteredRows(s, answer, limit)
  }
}
async function loadTray(current) {
  let error = "",
    ids = [...s.selected],
    items = [],
    plan = null
  if (ids.length) {
    const generation = s.snapshot.generation
    if (!s.job) {
      try {
        plan = await invoke("review", { generation, ids })
        ids = plan.ids
      } catch (e) {
        error = String(e)
      }
    } else {
      error = "请等待当前任务结束后再确认清单。"
    }
    if (epoch !== current) return
    s.tray.offset = Math.min(s.tray.offset, Math.max(0, Math.floor((ids.length - 1) / limit) * limit))
    items = await invoke("details", { generation, ids: ids.slice(s.tray.offset, s.tray.offset + limit) })
  }
  if (epoch !== current) return
  review = plan
  root.innerHTML = v.tray(s, review, items, error, limit)
}

async function refreshDrives(redraw = true) {
  s.loading = true
  try {
    s.drives = await invoke("drives")
    s.driveError = ""
  } catch (e) {
    s.driveError = String(e)
    s.drives = []
  }
  s.loading = false
  if (redraw && (s.page === "home" || !s.snapshot)) await render()
}
function updateActivity() {
  const box = $("#activity")
  box.hidden = !s.job
  if (!s.job) {
    box.replaceChildren()
    return
  }
  const key = [s.job.id, s.job.progress.activity, s.job.progress.paused, s.job.progress.cancelling].join("-")
  if (box.dataset.key !== key || !box.firstChild) {
    box.dataset.key = key
    box.innerHTML = v.activity(s.job)
  } else {
    const p = s.job.progress
    $(".job-metrics").textContent =
      s.job.kind === "scan"
        ? `${number(p.files)} 个文件 · ${bytes(p.bytes)}`
        : `${p.total ? number(p.done) + " / " + number(p.total) + " 项" : ""}${p.readBytes ? "　已读取 " + bytes(p.readBytes) : ""}`
    const current = $(".current")
    current.textContent = p.current
    current.title = p.current
    $(".elapsed").textContent = durationShort(p.elapsedMs)
    if (p.total) $(".load-line i").style.width = clamp((p.done / p.total) * 100, 0, 100) + "%"
  }
  if (s.job.kind === "scan" && !s.snapshot && $(".live-panel")) {
    const tmp = document.createElement("div")
    tmp.innerHTML = v.scanView(s.job.progress)
    $(".live-rows").replaceWith(tmp.querySelector(".live-rows"))
    $(".scan-circle").innerHTML = tmp.querySelector(".scan-circle").innerHTML
  }
}
function durationShort(ms) {
  if (ms < 1000) return Math.floor(ms) + " 毫秒"
  if (ms < 60000) return (ms / 1000).toFixed(1) + " 秒"
  return Math.floor(ms / 60000) + " 分 " + Math.floor((ms / 1000) % 60) + " 秒"
}

async function poll(initial = false) {
  clearTimeout(pollTimer)
  const seq = ++pollSeq
  let status
  try {
    status = await invoke("status", { following: s.job?.id ?? null })
  } catch (e) {
    if (seq === pollSeq && s.job) pollTimer = setTimeout(() => launch(poll), 850)
    throw e
  }
  if (seq !== pollSeq) return
  const oldJob = s.job?.id
  const oldGeneration = s.snapshot?.generation
  if (!status.progressOnly) s.snapshot = status.snapshot
  s.job = status.job
  const end = status.last
  let shouldRender = initial || oldJob !== s.job?.id || oldGeneration !== s.snapshot?.generation
  if (oldGeneration !== s.snapshot?.generation) {
    assistant.clearContext()
    s.now = Math.floor(Date.now() / 1000)
    s.selected.clear()
    s.tray.offset = 0
    s.idle.offset = 0
    s.copies.offset = 0
    s.search.offset = 0
    s.map.offset = 0
    s.map.text = ""
    s.map.folder = s.snapshot?.home ?? 0
    if (dialogs.isOpen() && !$(".preferences[open],.ai-config[open]")) dialogs.closeDialog()
  }
  if (initial && (s.job || s.snapshot)) s.page = "map"
  let chain = false
  if (end && end.id !== last) {
    last = end.id
    shouldRender = true
    if (end.cancelled) {
      notify("任务已取消")
      nextPage = null
    } else if (end.error) {
      notify(end.error, true, 7000)
      nextPage = null
    } else if (end.report) {
      if (end.report.moved) {
        s.selected.clear()
        s.page = "home"
      }
      dialogs.completion(end.report)
      launch(refreshDrives)
    } else if (end.kind === "scan" && s.snapshot) {
      if (nextPage) {
        chain = nextPage === "copies" && s.page === "copies"
        nextPage = null
      }
      if (s.snapshot.stats.errors && s.snapshot.stats.files === 0)
        notify("未能完整读取该位置，请查看扫描报告", true)
    } else if (end.kind === "duplicates" && s.snapshot) {
      s.copies.offset = 0
      if (s.page !== "copies") notify(`查重完成 · ${number(s.snapshot.duplicates.groups)} 组重复`)
    }
  }
  updateActivity()
  if (s.job) pollTimer = setTimeout(() => launch(poll), document.hidden ? 750 : 160)
  if (shouldRender) await render()
  if (chain && !s.job) await startDuplicates()
}
async function start(cmd, args, target = null) {
  if (s.job || launching) return
  launching = true
  let job
  try {
    job = await invoke(cmd, args)
  } finally {
    launching = false
  }
  if (job == null) return
  if (target) {
    s.page = target
    nextPage = target
  }
  await poll()
}
async function startDuplicates() {
  if (!s.snapshot || s.job) return
  await start("duplicates", { generation: s.snapshot.generation, minimum: s.copies.minimum })
}
async function choose(type, value, confirmed = false) {
  if (s.job || launching) return
  if (s.selected.size && !confirmed) {
    pendingScan = [type, value]
    dialogs.confirmDiscard()
    return
  }
  const target = s.page === "copies" || s.page === "idle" ? s.page : "map"
  const workers = s.workers
  if (type === "pick") await start("pick_folders", { workers }, target)
  else if (type === "rescan") await start("rescan", { workers }, target)
  else {
    const keys = type === "drive" ? [s.drives[value]?.key].filter(Boolean) : s.drives.map((d) => d.key)
    if (keys.length) await start("scan_drives", { keys, workers }, target)
  }
}
async function details(id) {
  if (!s.snapshot) return
  const gen = s.snapshot.generation
  const [row] = await invoke("details", { generation: gen, ids: [id] })
  if (s.snapshot?.generation === gen) await dialogs.details(s, row, invoke)
}
function updateChoice(el, id) {
  const chosen = s.selected.has(id)
  el.classList.toggle("chosen", chosen)
  el.setAttribute("aria-pressed", String(chosen))
  el.title = chosen ? "从清单移除" : "加入清理清单"
  el.setAttribute(
    "aria-label",
    el.title + " " + (el.closest(".entry")?.querySelector("bdi")?.textContent || ""),
  )
  el.innerHTML = icon(chosen ? "check" : "add", 15)
}
function refreshChoices() {
  launch(syncWindow)
  document.querySelectorAll(".toggle-item").forEach((el) => updateChoice(el, Number(el.dataset.value)))
  $("#nav-count").textContent = number(s.selected.size)
  $("#nav-count").classList.toggle("lit", s.selected.size > 0)
}
async function toggle(id) {
  if (s.job?.kind === "cleanup") return
  if (s.selected.has(id)) s.selected.delete(id)
  else if (s.selected.size < 20000) s.selected.add(id)
  else {
    notify("一次最多选择 20,000 项，请分批处理", true)
    return
  }
  if (s.page === "tray") await render()
  else {
    refreshChoices()
    if (s.selected.size === 1 && s.selected.has(id)) notify("已加入清理清单")
  }
}
async function suggest(group) {
  const generation = s.snapshot.generation,
    policy = s.copies.policy
  const { ids, keepers, truncated } = await invoke("suggest", { generation, policy, group })
  if (generation !== s.snapshot?.generation || policy !== s.copies.policy || s.job || s.page !== "copies")
    return
  for (const id of keepers) s.selected.delete(id)
  let n = 0
  for (const id of ids) {
    if (s.selected.size >= 20000) break
    if (!s.selected.has(id)) {
      s.selected.add(id)
      n++
    }
  }
  refreshChoices()
  notify(`新增 ${number(n)} 份副本到清理清单${truncated || s.selected.size >= 20000 ? "，请分批处理" : ""}`)
}

async function handle(el) {
  const { action: a, value } = el.dataset
  const id = Number(value)
  if (a.startsWith("ai-")) return assistant.action(s, a, value)
  switch (a) {
    case "nav":
      s.page = value
      await render()
      break
    case "preferences":
      dialogs.preferences(s)
      break
    case "hide-window":
      await invoke("hide_to_tray")
      dialogs.closeDialog()
      break
    case "quit-app":
      await invoke("quit_app")
      break
    case "theme":
      s.theme = document.documentElement.dataset.theme === "dark" ? "light" : "dark"
      save("theme", s.theme)
      updateTheme()
      break
    case "report":
      dialogs.report(s)
      break
    case "close":
      dialogs.closeDialog()
      break
    case "refresh-drives":
      await refreshDrives()
      break
    case "drive":
    case "pick":
    case "scan-all":
    case "rescan":
      await choose(a, id)
      break
    case "continue-scan": {
      dialogs.closeDialog()
      const [type, v] = pendingScan
      pendingScan = null
      await choose(type, v, true)
      break
    }
    case "scan-again":
      dialogs.closeDialog()
      await choose("rescan")
      break
    case "pause":
    case "resume":
    case "cancel":
      if (s.job) {
        await invoke("control", { id: s.job.id, op: a })
        await poll()
      }
      break
    case "folder":
      dialogs.closeDialog()
      openFolder(id)
      await render()
      break
    case "details":
      await details(id)
      break
    case "reveal":
      await invoke("reveal", { generation: s.snapshot.generation, id })
      break
    case "up":
      goUp()
      break
    case "mode":
      s.map.mode = value
      save("mode", value)
      await render()
      break
    case "page":
      s[s.page].offset = id
      if (s.page === "tray") await render()
      else await loadRows()
      break
    case "toggle":
      await toggle(id)
      break
    case "detail-toggle":
      dialogs.closeDialog()
      await toggle(id)
      break
    case "reset":
      s.idle = idleDefaults()
      await render()
      break
    case "all-large":
      s.idle.days = 0
      s.idle.text = ""
      s.idle.extension = ""
      s.idle.kind = "all"
      s.idle.offset = 0
      await render()
      break
    case "global-search":
      s.page = "search"
      await render()
      break
    case "find-duplicates":
      await startDuplicates()
      break
    case "suggest":
      await suggest(value == null ? null : id)
      break
    case "more-members": {
      const g = copyPage.groups.find((group) => group.id === id)
      if (!g) return
      const offset = g.members.items.length
      el.disabled = true
      const page = await invoke("group_members", {
        generation: s.snapshot.generation,
        group: id,
        offset,
        oldest: s.copies.policy === "oldest",
      })
      if (!el.isConnected || s.page !== "copies") return
      g.members.items.push(...page.items)
      $("#group-" + id).outerHTML = v.groupRows(s, g)
      break
    }
    case "clear-selection":
      s.selected.clear()
      s.tray.offset = 0
      await render()
      break
    case "confirm": {
      const current = review
      if (!current || s.job) return
      const rows = await invoke("details", {
        generation: s.snapshot.generation,
        ids: current.ids.slice(0, 8),
      })
      if (current === review && s.page === "tray") dialogs.confirmReview(current, rows)
      break
    }
    case "apply":
      if (review?.token !== id || !s.snapshot || s.job) break
      dialogs.closeDialog()
      await start("recycle", { generation: s.snapshot.generation, token: id })
      break
    case "clear-index":
      dialogs.confirmClear()
      break
    case "do-clear":
      dialogs.closeDialog()
      await invoke("clear_index")
      assistant.clearContext()
      s.page = "home"
      s.selected.clear()
      s.snapshot = null
      await poll()
      s.search = defaults()
      s.idle = idleDefaults()
      s.map.text = ""
      copyPage = null
      await render()
      notify("本次扫描记录已清除")
      break
  }
}
async function input(el) {
  const { id, value } = el
  const f = s[s.page]
  switch (id) {
    case "pref-theme":
      s.theme = value
      save("theme", value)
      updateTheme()
      return
    case "pref-close":
      s.toTray = value === "tray"
      save("close", value)
      await syncWindow()
      return
    case "pref-motion":
      s.motion = value
      save("motion", value)
      updateTheme()
      return
    case "workers":
      s.workers = Number(value)
      save("workers", value)
      return
    case "space":
      s.space = value
      save("space", value)
      s.map.offset = 0
      await render()
      return
    case "minimum":
      s.copies.minimum = Number(value)
      save("minimum", value)
      return
    case "keep":
      s.copies.policy = value
      await loadRows()
      return
    case "sort":
      f.sort = value
      break
    case "kind":
      f.kind = value
      break
    case "eligible":
      f.onlyEligible = el.checked
      break
    case "time-field":
      f.time = value
      f.offset = 0
      await render()
      return
    case "search":
      f.text = value.slice(0, 512)
      break
    case "ext":
      f.extension = value
      break
    case "min-size":
    case "days": {
      const n = clamp(Math.floor(Number(value) || 0), 0, Number(el.max))
      if (id === "days") f.days = n
      else f.mb = n
      break
    }
    default:
      return
  }
  f.offset = 0
  rowEpoch++
  clearTimeout(searchTimer)
  if (el.tagName === "INPUT" && el.type !== "checkbox") searchTimer = setTimeout(() => launch(loadRows), 160)
  else await loadRows()
}
document.addEventListener("click", (e) => {
  const button = e.target.closest("[data-action]")
  if (button && !button.disabled) launch(() => handle(button))
  if (e.target === $("#modal")) {
    const box = e.target.getBoundingClientRect()
    if (e.clientX < box.left || e.clientY < box.top || e.clientX > box.right || e.clientY > box.bottom)
      dialogs.closeDialog()
  }
})
document.addEventListener("input", (e) => {
  if (e.target.matches("input:not([type=checkbox])") && !e.isComposing) launch(() => input(e.target))
})
document.addEventListener("compositionend", (e) => launch(() => input(e.target)))
document.addEventListener("change", (e) => {
  if (e.target.matches("select,input[type=checkbox]")) launch(() => input(e.target))
  if (e.target.type === "number" && e.target.id !== "")
    e.target.value = String(clamp(Math.floor(Number(e.target.value) || 0), 0, Number(e.target.max)))
})
document.addEventListener("keydown", (e) => {
  if (e.key === "F5" || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r")) {
    e.preventDefault()
    if (!dialogs.isOpen() && s.snapshot) launch(() => choose("rescan"))
    else if (!dialogs.isOpen() && s.page === "home") launch(refreshDrives)
    return
  }
  if (dialogs.isOpen()) return
  if ((e.ctrlKey || e.metaKey) && e.key === ",") {
    e.preventDefault()
    dialogs.preferences(s)
  } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f" && s.snapshot) {
    e.preventDefault()
    s.page = "search"
    launch(render)
  } else if (e.altKey && e.key === "ArrowUp") {
    e.preventDefault()
    goUp()
  } else if (e.key === "Escape" && s.page === "search") {
    s.page = "map"
    launch(render)
  }
})
document.addEventListener("pointerover", (e) => {
  const row = e.target.closest("[data-link]")
  if (row && (!e.relatedTarget || !row.contains(e.relatedTarget))) chart?.fromList(Number(row.dataset.link))
})
document.addEventListener("pointerout", (e) => {
  const row = e.target.closest("[data-link]")
  if (row && (!e.relatedTarget || !row.contains(e.relatedTarget))) chart?.fromList(null)
})
matchMedia("(prefers-color-scheme: light)").addEventListener("change", updateTheme)
async function nativeAction(action) {
  await poll()
  if (action === "close" || action === "quit") {
    if (s.job || s.selected.size) dialogs.exitPrompt(s, action === "quit")
    else await invoke("quit_app")
  } else if (action === "preferences" && !dialogs.isOpen()) dialogs.preferences(s)
  else if ((action === "pick" || action === "rescan") && !dialogs.isOpen() && !s.job) await choose(action)
}
updateTheme()
launch(async () => {
  if (window.__TAURI__?.event)
    await window.__TAURI__.event.listen("luma-shell", (event) => launch(() => nativeAction(event.payload)))
  await render()
  await Promise.all([refreshDrives(), poll(true)])
})
