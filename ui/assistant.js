import { button, bytes, number, escape as esc, icon, iconButton as ib, select } from "./common.js"
import { show, closeDialog, isOpen } from "./dialogs.js"

const $ = (selector) => document.querySelector(selector)
const storageKey = "luma.connection"
const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args)
const presets = [
  ["解释这些文件", "这些文件和目录通常有什么用途？可能由哪些程序生成？请说明判断依据和应当核实的地方。"],
  ["清理建议", "我想安全地腾出磁盘空间。请按收益和风险列出最值得先核实的项目，说明哪些应当保留。"],
  ["评估风险", "哪些项目可能是系统、软件或个人资料的重要组成部分？请说明移走它们的风险和核对方法。"],
]
function suggestions() {
  if (mode === "none")
    return [
      ["查找大文件", "怎样安全地找出长期不用的大文件和目录？"],
      ["整理建议", "我想整理磁盘，请按风险高低列出建议和开始前的准备。"],
      ["识别副本", "两份内容相同的文件，怎样判断哪份更适合保留？"],
    ]
  if (mode === "summary")
    return [
      ["分析占用", "根据扫描统计，有哪些值得关注的现象？请区分已知数据和推测。"],
      ["清理建议", "结合这次扫描汇总，建议我下一步重点查看哪些类型的文件，如何安全核实？"],
      ["读懂统计", "请解释逻辑大小、分配空间、扫描跳过项和预估可释放空间之间的关系。"],
    ]
  if (mode === "items" && group != null)
    return [
      ["保留哪份", "这组内容相同的文件中，哪些更适合保留？如果缺少重要信息，请说明核对方法。"],
      ...presets.slice(1),
    ]
  return presets
}

function updateWelcome() {
  const welcome = $(".ai-welcome")
  if (!welcome) return
  const title = welcome.querySelector("h3"),
    note = welcome.querySelector("p")
  title.textContent = "想了解哪些文件？"
  note.textContent = "我能解释常见用途、梳理占用和风险。所有操作都由你决定。"
  if (preview) {
    const data = JSON.parse(preview)
    const summary = data["扫描汇总"],
      items = data["项目"]
    if (items?.length) {
      const first = items[0],
        groupSize = data["内容比对"]?.["该组共计"]
      title.textContent = first["名称"]
        ? items.length === 1
          ? first["名称"]
          : `${first["名称"]} 等 ${items.length} 项`
        : `已隐藏名称 · ${items.length} 项`
      if (groupSize) {
        note.textContent = `共 ${number(groupSize)} 份相同内容 · 每份 ${bytes(first["逻辑字节"])} · 可帮助你核对保留策略`
      } else if (items.length === 1) {
        const days = first["扫描时距上次修改天数"]
        note.textContent = [
          first["类型"],
          bytes(first["逻辑字节"]),
          days != null ? (days ? `${number(days)} 天前修改` : "最近一天内修改") : "",
          first["保护原因"],
        ]
          .filter(Boolean)
          .join(" · ")
      } else {
        const folders = items.filter((r) => r["类型"] === "目录").length
        note.textContent = `${items.length - folders} 个文件 · ${folders} 个目录 · 可帮助你分析用途和风险`
      }
    } else if (summary) {
      title.textContent = "从这次扫描开始"
      note.textContent = `${number(summary["文件数"])} 个文件 · ${number(summary["目录数"])} 个目录 · 共 ${bytes(summary["逻辑字节"])}`
    }
  }
  title.title = title.textContent
  welcome.querySelectorAll(".ai-prompts button").forEach((el, i) => (el.textContent = suggestions()[i][0]))
}
const blank = () => ({ url: "", model: "", hasKey: false, saved: false })
let group = null,
  pageIds = []
let profile = blank(),
  configured = false,
  turns = [],
  draft = "",
  scope = null,
  preview = "",
  version = 0,
  requestId = 0,
  busy = 0,
  error = "",
  previous = null
let state = null,
  fromSettings = false,
  fromAssistant = false,
  mode = "none",
  names = true,
  includeHistory = false,
  loading = false
function stored() {
  try {
    const { url, model, saved, sessionKey } = JSON.parse(localStorage.getItem(storageKey)) || {}
    if (typeof url === "string" && typeof model === "string")
      return {
        url,
        model,
        saved: saved === true,
        hasKey: saved === true,
        needsKey: sessionKey === true && !saved,
      }
  } catch {
    /* Start without saved connection. */
  }
  return blank()
}
profile = stored()
function saveConnection() {
  const { url, model, saved } = profile
  try {
    localStorage.setItem(
      storageKey,
      JSON.stringify({ url, model, saved, sessionKey: profile.hasKey && !saved }),
    )
  } catch {
    /* Optional. */
  }
}
function stop() {
  if (!busy) return
  const id = busy
  busy = 0
  invoke("ai_stop", { id }).catch(() => {})
}
function resetAnswers() {
  stop()
  turns = []
  draft = ""
  includeHistory = false
  error = ""
}
export function clearContext() {
  version++
  resetAnswers()
  scope = null
  preview = ""
  previous = null
  pageIds = []
  group = null
  fromAssistant = false
}
function message(text, bad = false) {
  const el = $("#connection-status")
  if (el) {
    el.textContent = text
    el.classList.toggle("bad", bad)
  }
}
function scopeChoices() {
  const choices = [["none", "仅提问"]]
  if (state?.snapshot) {
    choices.push(["summary", "扫描汇总"])
    if (previous?.length)
      choices.push(["items", group != null ? `同组 ${previous.length} 份` : `指定的 ${previous.length} 项`])
    if (pageIds.length) choices.push(["page", `本页前 ${pageIds.length} 项`])
    if (state.selected.size) choices.push(["selection", `清单前 ${Math.min(12, state.selected.size)} 项`])
  }
  return choices
}
function makeScope() {
  const ids =
    mode === "items"
      ? previous
      : mode === "page"
        ? pageIds
        : mode === "selection"
          ? [...state.selected].slice(0, 12)
          : []
  return {
    generation: state.snapshot?.generation ?? null,
    summary: mode === "summary",
    names: !!names,
    ids: ids || [],
    group: mode === "items" ? group : null,
  }
}
const inChat = () => isOpen() && !!$("#ai-compose")
function renderPreview() {
  const el = $("#context-preview")
  if (!el) return
  updateWelcome()
  const linked = includeHistory && turns.length > 0
  const previousText = linked
    ? turns
        .slice(-2)
        .map(({ question, answer }) => `上文 · 你\n${question}\n\n上文 · 助手\n${answer}`)
        .join("\n\n") + "\n\n"
    : ""
  el.textContent = loading
    ? "正在准备预览…"
    : previousText + (preview || "没有附加扫描数据。") + "\n\n发送时将包含内置只读提示词和当前问题。"
  const note = $("#context-note")
  note.textContent =
    (mode === "none"
      ? "不附带扫描资料"
      : mode === "summary"
        ? "仅统计数字，不含名称"
        : names
          ? "含名称和属性，不含完整路径或内容"
          : "仅属性，隐藏名称") + (linked ? ` · 附带最近 ${Math.min(turns.length, 2)} 轮对话` : "")
  $("#ai-send").disabled = loading || !configured || (!preview && mode !== "none")
}
async function refreshScope() {
  const current = ++version
  scope = makeScope()
  preview = ""
  loading = true
  renderPreview()
  try {
    const text = await invoke("ai_preview", { scope })
    if (version !== current) return
    preview = text
  } catch (e) {
    if (version === current) error = String(e)
  }
  if (version === current) {
    loading = false
    renderPreview()
    renderErrors()
  }
}
function renderErrors() {
  const status = $("#ai-error")
  if (status) {
    status.hidden = !error
    status.textContent = error
  }
}
function conversation() {
  const transcript = $("#ai-transcript")
  if (!transcript) return
  const bottom = () => {
    transcript.scrollTop = transcript.scrollHeight
  }
  if (!turns.length && !busy) {
    transcript.innerHTML = `<div class="ai-welcome"><span class="ai-mark">${icon("spark", 26)}</span>
       <h3 class="cut" dir="auto">想了解哪些文件？</h3><p>我能解释常见用途、梳理占用和风险。所有操作都由你决定。</p>
       <div class="ai-prompts">${suggestions()
         .map(([label], i) => button("ai-prompt", label, "", "", `data-value="${i}"`))
         .join("")}</div>
       ${configured ? "" : button("ai-config", "设置 API 和模型", "settings", "primary")}</div>`
  } else {
    transcript.replaceChildren()
    const add = (kind, text) => {
      const node = document.createElement("div")
      node.className = "ai-message " + kind
      const tag = document.createElement("b")
      tag.textContent = kind === "user" ? "你" : "只读助手"
      const body = document.createElement("div")
      // Remote text is inert even if a model replies with HTML, a link,
      // a script or a string resembling a privileged UI action.
      body.textContent = text
      node.append(tag, body)
      transcript.append(node)
    }
    for (const turn of turns) {
      add("user", turn.question)
      add("assistant", turn.answer)
    }
    if (busy) {
      add("user", draft)
      add("assistant", "正在等待回答…")
    }
    requestAnimationFrame(bottom)
  }
  $("#ai-history").closest("label").hidden = !turns.length
  $("#ai-history").checked = includeHistory
  $("#ai-send").hidden = !!busy
  $("#ai-stop").hidden = !busy
  for (const el of document.querySelectorAll(
    "#ai-compose textarea,#ai-context,#ai-history,#ai-names,.ai-controls button",
  ))
    el.disabled = !!busy
  renderErrors()
  renderPreview()
}
async function chat() {
  if (!state) return
  const choices = scopeChoices()
  if (!choices.some(([id]) => id === mode)) mode = "none"
  let target = "尚未配置模型"
  if (profile.url) {
    try {
      target = `${esc(profile.model)} · ${esc(new URL(profile.url).host)}`
    } catch {
      target = "请检查 API 地址"
    }
  }
  show(
    "AI 助手",
    `<div class="ai-provider"><span class="tag good">${icon("shield", 13)} 只读</span><span class="cut" title="${esc(profile.url)}">${target}</span>
      <div class="ai-controls">${ib("ai-new", "refresh", "清空对话")}${ib("ai-config", "settings", "连接设置")}</div></div>
    <div id="ai-transcript" role="log" aria-live="polite"></div>
    <div id="ai-compose">
      <div class="ai-options">${select("ai-context", "发送范围", choices, mode, "compact")}
        <label class="check" id="ai-names-label" ${["selection", "items", "page"].includes(mode) ? "" : "hidden"}><input type="checkbox" id="ai-names" ${names ? "checked" : ""}>包含名称</label>
        <label class="check"><input type="checkbox" id="ai-history">附带上文</label>
        <details id="ai-preview"><summary>发送预览 ${icon("down", 13)}</summary><pre id="context-preview"></pre></details>
      </div>
      <div class="ai-input"><textarea maxlength="4000" spellcheck="false" id="ai-question" aria-label="向 AI 提问" placeholder="输入问题，按 Enter 发送，Shift + Enter 换行"></textarea>
        ${button("ai-send", "发送", "up", "primary", 'id="ai-send" disabled')}${button("ai-stop", "停止", "stop", "", 'id="ai-stop" hidden')}</div>
      <div class="ai-meta"><small id="context-note"></small><small>回答仅供参考</small></div>
      <div id="ai-error" role="alert" hidden></div>
    </div>`,
    "",
    "ai-chat",
  )
  $("#ai-question").value = draft
  conversation()
  await refreshScope()
  if (inChat() && !busy) $("#ai-question").focus()
}
export async function openAssistant(s, ids = null, groupId = null) {
  state = s
  pageIds = Array.from(document.querySelectorAll("#results .entry[data-row]"))
    .slice(0, 12)
    .map((el) => Number(el.dataset.row))
  if (mode === "page") {
    mode = "none"
    includeHistory = false
  }
  if (ids?.length || !previous) {
    if (ids?.length) resetAnswers()
    group = groupId
    previous = ids?.slice(0, 12) || []
    mode = ids?.length ? "items" : s.snapshot ? "summary" : "none"
    names = true
  }
  if (!configured && profile.url && profile.model) {
    if (profile.saved) {
      // The OS keychain is opened only after a deliberate action.
      error = "请在连接设置中确认使用已保存的密钥。"
    } else if (profile.needsKey) {
      error = "上次使用了临时密钥。请重新输入，或在连接设置中选择不使用密钥。"
    } else if (!profile.hasKey) {
      try {
        profile = await invoke("ai_configure", {
          connection: {
            url: profile.url,
            model: profile.model,
            key: "",
            restore: false,
            remember: false,
            removeSaved: false,
          },
        })
        configured = true
      } catch (e) {
        error = String(e)
      }
    }
  }
  await chat()
}

export function settings(s, fromChat = false, preferences = false) {
  state = s
  fromAssistant = fromChat
  fromSettings = preferences
  const field = (label, id, placeholder, value, type = "text") =>
    `<label class="ai-field"><span>${label}</span><input type="${type}" id="${id}" value="${esc(value)}" spellcheck="false" autocomplete="off" autocapitalize="off" maxlength="${type === "password" ? 2048 : 1024}" placeholder="${esc(placeholder)}"></label>`
  show(
    "AI 连接设置",
    `<div class="ai-settings">
    <div class="ai-notice">${icon("shield", 20)}<span><b>只读问答</b><small>支持 OpenAI 兼容的 Chat Completions 接口。只有主动测试或发送问题才会联网。</small></span></div>
    ${field("API 地址", "ai-url", "https://api.openai.com/v1 或 http://127.0.0.1:11434/v1", profile.url, "url")}
    ${field("模型名称", "ai-model", "填写服务提供的模型 ID", profile.model)}
    ${field("API Key", "ai-key", profile.hasKey ? "已配置 · 留空保留原密钥" : profile.needsKey ? "请重新输入上次的临时密钥" : "本机无需认证时可留空", "", "password")}
    <div class="ai-key-options"><label class="check"><input type="checkbox" id="ai-remember" ${profile.saved ? "checked" : ""}>使用系统凭据库记住密钥</label>
      <label class="check" ${profile.hasKey || profile.needsKey ? "" : "hidden"}><input type="checkbox" id="ai-nokey">不使用密钥</label></div>
    <p class="note">远程接口须使用 HTTPS。本机支持 HTTP。不勾选记住时，密钥仅在本次运行有效。连接测试会保存设置并发送一条不含扫描数据的简短问题，服务商可能计费。</p>
    <div id="connection-status" role="status"></div></div>`,
    (profile.url ? button("ai-forget", "清除连接", "", "plain") : "") +
      button("ai-test", "测试连接", "scan") +
      button("ai-save", fromChat ? "保存并返回" : "保存", "check", "primary"),
    "ai-config",
  )
  $("#ai-url").focus()
}
async function configure(test) {
  const url = $("#ai-url").value,
    model = $("#ai-model").value.trim()
  const key = $("#ai-key").value.trim(),
    empty = $("#ai-nokey").checked
  if (profile.needsKey && !key && !empty) {
    message("请重新输入临时密钥，或明确选择不使用密钥。", true)
    $("#ai-key").focus()
    return
  }
  const restore = !configured && profile.saved && !key && !empty
  const remember = $("#ai-remember").checked && !empty
  const connection = {
    url,
    model,
    key: empty ? "" : key || (profile.hasKey || restore ? null : ""),
    remember,
    restore,
    removeSaved: profile.saved && !remember,
  }
  const current = $(".ai-settings")
  const controls = [...document.querySelectorAll(".ai-config .dlg-bottom button,.ai-config input")]
  controls.forEach((el) => (el.disabled = true))
  message(test ? "正在测试连接…" : "正在保存…")
  try {
    const result = await invoke("ai_configure", { connection })
    if (profile.url !== result.url || profile.model !== result.model || key || empty) {
      turns = []
      includeHistory = false
    }
    profile = result
    configured = true
    error = ""
    saveConnection()
    if (!current.isConnected) return
    $("#ai-key").value = ""
    $("#ai-key").placeholder = profile.hasKey ? "已配置 · 留空保留原密钥" : "本机无需认证时可留空"
    $("#ai-nokey").checked = false
    $("#ai-nokey").closest("label").hidden = !profile.hasKey
    $("#ai-remember").checked = profile.saved
    if (test) {
      if (!$(".ai-config [data-action=ai-forget]"))
        $(".ai-config .dlg-bottom").insertAdjacentHTML(
          "afterbegin",
          button("ai-forget", "清除连接", "", "plain", "disabled"),
        )
      busy = ++requestId
      const id = busy
      try {
        await invoke("ai_ask", {
          request: {
            id,
            model: profile.model,
            url: profile.url,
            scope: { generation: null, summary: false, ids: [], names: false },
            preview: "",
            history: [],
            question: "请只回复连接成功。",
          },
        })
        if (current.isConnected) message("已连接 · 模型返回了文字回答")
      } finally {
        if (id === busy) busy = 0
      }
    } else if (fromAssistant) await chat()
    else if (fromSettings) {
      const { preferences } = await import("./dialogs.js")
      preferences(state)
    } else closeDialog()
  } catch (e) {
    if (current.isConnected) message(String(e), true)
  } finally {
    controls.forEach((el) => (el.disabled = false))
    if (current.isConnected && $(".ai-config [data-action=ai-forget]"))
      $(".ai-config [data-action=ai-forget]").disabled = false
    if (current.isConnected && $("#ai-nokey").checked) {
      $("#ai-key").disabled = true
      $("#ai-remember").disabled = true
    }
  }
}

async function send() {
  if (!configured || !inChat() || busy || loading || $("#ai-send").disabled) return
  draft = $("#ai-question").value.trim()
  if (!draft) {
    $("#ai-question").focus()
    return
  }
  const id = (busy = ++requestId)
  $("#ai-preview").open = false
  error = ""
  const history = includeHistory ? turns.slice(-2) : []
  const request = { id, url: profile.url, model: profile.model, question: draft, scope, preview, history }
  conversation()
  try {
    const answer = await invoke("ai_ask", { request })
    if (id !== busy) return
    turns.push({ question: draft, answer })
    turns = turns.slice(-10)
    draft = ""
  } catch (e) {
    if (id === busy) error = String(e)
  } finally {
    if (busy === id) {
      busy = 0
      if (inChat()) {
        $("#ai-question").value = draft
        conversation()
        $("#ai-question").focus()
      }
    }
  }
}
export async function action(s, a, value) {
  switch (a) {
    case "ai-open":
      await openAssistant(s)
      break
    case "ai-item":
      await openAssistant(s, [Number(value)])
      break
    case "ai-group": {
      const list = [...document.querySelectorAll(`#group-${Number(value)} .entry[data-row]`)]
        .slice(0, 12)
        .map((el) => Number(el.dataset.row))
      if (list.length) await openAssistant(s, list, Number(value))
      break
    }
    case "ai-config":
      settings(s, inChat(), !!$(".prefs"))
      break
    case "ai-new":
      resetAnswers()
      await chat()
      break
    case "ai-prompt":
      draft = suggestions()[Number(value)][1]
      $("#ai-question").value = draft
      $("#ai-question").focus()
      break
    case "ai-test":
    case "ai-save":
      await configure(a === "ai-test")
      break
    case "ai-stop":
      stop()
      error = "已停止等待回答。已发出的请求可能仍由服务商处理。"
      conversation()
      break
    case "ai-send":
      await send()
      break
    case "ai-forget":
      try {
        await invoke("ai_forget", { saved: profile.saved })
        profile = blank()
        configured = false
        resetAnswers()
        localStorage.removeItem(storageKey)
        settings(s, fromAssistant, fromSettings)
        message("连接及密钥已清除")
      } catch (e) {
        message(String(e), true)
      }
      break
  }
}
document.addEventListener("change", (e) => {
  const el = e.target
  if (el.id === "ai-context" || el.id === "ai-names") {
    mode = $("#ai-context").value
    names = $("#ai-names").checked
    $("#ai-names-label").hidden = !["items", "selection", "page"].includes(mode)
    includeHistory = false
    $("#ai-history").checked = false
    error = ""
    refreshScope()
  } else if (el.id === "ai-history") {
    includeHistory = el.checked
    renderPreview()
  } else if (el.id === "ai-nokey") {
    $("#ai-key").disabled = el.checked
    $("#ai-remember").disabled = el.checked
    if (el.checked) {
      $("#ai-key").value = ""
      $("#ai-remember").checked = false
    }
  }
})
document.addEventListener("pointerdown", (e) => {
  const preview = $("#ai-preview[open]")
  if (preview && !preview.contains(e.target)) preview.open = false
})
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && $("#ai-preview[open]")) {
    e.preventDefault()
    $("#ai-preview").open = false
    $("#ai-preview summary").focus()
    return
  }
  if (e.target.id === "ai-question" && e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault()
    send()
  }
})
document.addEventListener("input", (e) => {
  if (e.target.id === "ai-question") draft = e.target.value
})
$("#modal").addEventListener("close", () => {
  if (!isOpen()) {
    version++
    stop()
  }
})
