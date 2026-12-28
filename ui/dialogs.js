import {
  bytes,
  button,
  date,
  duration,
  escape as esc,
  fileIcon,
  icon,
  iconButton as ib,
  number,
  safeName as name,
  select,
  size,
} from "./common.js"
import { attr, rootName } from "./views.js"

const dialog = document.querySelector("#modal")
let url = null,
  seq = 0
dialog.addEventListener("close", () => {
  if (dialog.open) return
  seq++
  if (url) URL.revokeObjectURL(url)
  url = null
  dialog.replaceChildren()
})

export function closeDialog() {
  dialog.close()
}
export function isOpen() {
  return dialog.open
}
function line(k, v) {
  return `<div><dt>${esc(k)}</dt><dd>${esc(v)}</dd></div>`
}
export function show(title, body, buttons, style = "") {
  if (url) URL.revokeObjectURL(url)
  url = null
  const version = ++seq
  dialog.className = style
  dialog.innerHTML = `<div class="dlg-head"><h2 id="dialog-title">${esc(title)}</h2>${ib("close", "x", "关闭")}</div>
    <div class="dlg-body">${body}</div>${buttons ? `<div class="dlg-bottom">${buttons}</div>` : ""}`
  if (!dialog.open) dialog.showModal()
  const safe =
    dialog.querySelector(".dlg-bottom [data-action=close]") || dialog.querySelector("[data-action=close]")
  safe?.focus({ preventScroll: true })
  return version
}
export function preferences(s) {
  const row = (title, hint, el) =>
    `<div class="pref-row"><div><b>${title}</b><small>${hint}</small></div>${el}</div>`
  show(
    "偏好设置",
    `<div class="prefs">
    ${row(
      "外观",
      "切换深浅配色",
      select(
        "pref-theme",
        "外观",
        [
          ["dark", "深色"],
          ["light", "浅色"],
          ["system", "跟随系统"],
        ],
        s.theme,
      ),
    )}
    ${row(
      "界面动效",
      "尊重系统的减少动态效果设置",
      select(
        "pref-motion",
        "界面动效",
        [
          ["on", "开启"],
          ["off", "关闭"],
        ],
        s.motion,
      ),
    )}
    ${row(
      "扫描线程",
      "自动模式根据磁盘和目录密度调整",
      select(
        "workers",
        "扫描线程",
        [
          [0, "自动"],
          [1, "1 · 低负载"],
          [2, "2"],
          [4, "4"],
          [8, "8"],
          [16, "16"],
        ],
        s.workers,
      ),
    )}
    ${row(
      "关闭窗口",
      s.hasTray ? "隐藏后可从系统托盘重新打开" : "当前桌面未提供系统托盘",
      s.hasTray
        ? select(
            "pref-close",
            "关闭窗口",
            [
              ["exit", "退出应用"],
              ["tray", "隐藏到托盘"],
            ],
            s.toTray ? "tray" : "exit",
          )
        : "<small>退出应用</small>",
    )}
    ${row("AI 助手", "自定义接口、密钥和模型", button("ai-config", "连接设置", "spark"))}
    ${row("本地索引", "释放当前索引、查重缓存和清单", button("clear-index", "清除", "trash", "", s.job || !s.snapshot ? "disabled" : ""))}
    <div class="note">扫描结果与文件指纹只在本次运行期间保存在内存里。偏好设置会留在本机。</div>
    <div class="shortcuts"><b>快捷键</b><span><kbd>Ctrl</kbd> + <kbd>F</kbd> 搜索</span><span><kbd>Alt</kbd> + <kbd>↑</kbd> 上一级</span></div>
  </div>`,
    (s.hasTray ? button("hide-window", "隐藏到托盘", "hide", "plain") : "") +
      button("close", "完成", "", "primary"),
    "preferences",
  )
}
export function report(s) {
  const snap = s.snapshot
  if (!snap) return
  const stats = snap.stats,
    d = snap.duplicates
  const issues = stats.issues
    .map((x) => `<div class="issue"><bdi>${name(x.path)}</bdi><span>${esc(x.reason)}</span></div>`)
    .join("")
  const dups = d
    ? `<h3>内容比对</h3><dl>
    ${line("相同大小的候选文件", number(d.candidates))}
    ${line("抽样 / 完整哈希", number(d.sampled) + " / " + number(d.fullyHashed))}
    ${line("复用的指纹", number(d.cached))}
    ${line("读取量 / 查重用时", bytes(d.readBytes) + " / " + duration(d.elapsedMs))}
    ${line("无法比对", number(d.skipped))}
  </dl>`
    : ""
  show(
    "扫描报告",
    `
    <div class="report-roots">${snap.roots.map((p) => `<bdi>${name(p)}</bdi>`).join("")}</div>
    <dl>${line("文件 / 文件夹", number(stats.files) + " / " + number(stats.folders))}
      ${line("文件大小", bytes(snap.size))}
      ${line("占用空间", bytes(snap.allocated))}
      ${line("扫描用时", duration(stats.elapsedMs))}
      ${line("索引大小", bytes(stats.indexBytes))}
      ${line("已合并的硬链接", number(stats.hardLinks))}
      ${line("跳过 / 读取失败", number(stats.skipped) + " / " + number(stats.errors))}
    </dl>
    <p class="note">文件大小按内容长度统计。占用空间按文件系统报告的分配量估算。硬链接计一次，压缩、稀疏文件、共享数据块和系统保留空间会影响实际占用。</p>
    <p class="note">扫描会跳过链接、回收站、部分云端占位符和其他挂载点。未授权目录可能未计入，受保护位置仅供分析。</p>
    ${issues ? `<details open><summary>读取失败的目录（最多 24 个）</summary>${issues}</details>` : ""}
    ${dups}`,
    button("close", "完成", "", "primary"),
  )
}
export function confirmReview(review, rows) {
  const items = rows
    .map(
      (r) =>
        `<div class="confirm-item">${icon(fileIcon(r), 16)}<bdi title="${name(r.path)}">${name(r.path)}</bdi><span>${bytes(r.size)}</span></div>`,
    )
    .join("")
  show(
    "移入系统回收站？",
    `<div class="confirm-head">${icon("trash", 24)}<strong>${number(review.ids.length)} 项 · ${bytes(review.bytes)}</strong></div>
    <div class="confirm-list">${items}${review.ids.length > rows.length ? `<small>另有 ${number(review.ids.length - rows.length)} 项，完整内容可返回清单核对</small>` : ""}</div>
    <p>所有项目通过核对后才会开始回收。${review.duplicateChecks ? `将逐字节检查 ${number(review.duplicateChecks)} 份副本与保留文件。` : ""}</p>
    <p class="note">可在系统回收站中恢复。清空回收站通常才会释放磁盘空间，LumaDisk 不会自动清空。</p>`,
    button("close", "取消") + button("apply", "确认移入", "trash", "danger", attr(review.token)),
    "confirm-recycle",
  )
}
export function confirmDiscard() {
  show(
    "开始新的扫描？",
    `<p>新结果会替换当前索引，并清空待处理的选择。磁盘上的文件不会改动。</p>`,
    button("close", "取消") + button("continue-scan", "继续扫描", "scan", "primary"),
  )
}
export function exitPrompt(s, force = false) {
  const cleaning = s.job?.kind === "cleanup"
  const title = cleaning ? "正在核对或回收项目" : s.job ? "任务还在进行中" : "退出 LumaDisk？"
  const hint = cleaning
    ? "为避免中断回收，请等待操作完成。也可以先返回主窗口查看进度。"
    : s.job
      ? "退出将停止当前任务，本次扫描记录和清单不会保留。"
      : "退出后，本次扫描和清理清单将被清除。磁盘上的文件不会改动。"
  show(
    title,
    `<div class="exit-message">${icon(cleaning ? "shield" : "info", 22)}<p>${hint}</p></div>`,
    button("close", "返回") +
      (!cleaning
        ? button("quit-app", s.job ? "停止并退出" : "退出应用", "", force || !s.hasTray ? "primary" : "")
        : "") +
      (s.hasTray && !force ? button("hide-window", "隐藏到托盘", "hide", "primary") : ""),
    "exit-dialog",
  )
}
export function confirmClear() {
  show(
    "清除本次扫描记录？",
    `<p>将释放内存中的索引、查重指纹和清理清单。磁盘上的文件不会改动。</p>`,
    button("close", "取消") + button("do-clear", "确认清除", "", "primary"),
  )
}
export function completion(report) {
  show(
    report.stopped ? "清理已停止" : "已移入回收站",
    `<div class="confirm-head">${icon(report.stopped ? "warning" : "check", 23)}<strong>${number(report.moved)} / ${number(report.requested)} 项 · ${bytes(report.movedBytes)}</strong></div>
    ${report.stopped ? `<p>${esc(report.stopped)}</p>` : ""}
    <p class="note">移入回收站的项目可通过系统恢复。容量变化以系统显示为准。</p>`,
    button("close", "知道了") + button("scan-again", "重新扫描", "refresh", "primary"),
  )
}

const types = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  avif: "image/avif",
  bmp: "image/bmp",
  mp4: "video/mp4",
  webm: "video/webm",
  mp3: "audio/mpeg",
  m4a: "audio/mp4",
  wav: "audio/wav",
  ogg: "audio/ogg",
}
export async function details(s, row, invoke) {
  const chosen = s.selected.has(row.id)
  const ext = row.name.split(".").at(-1).toLowerCase()
  const text = /^(txt|log|md|csv|json|rs|toml|yaml|yml|ts|js|py|css)$/.test(ext)
  const mime = types[ext]
  const previewable = !row.dir && (text || mime) && !row.locked
  const locked = row.locked ? `<div class="note">${icon("lock", 14)} ${esc(row.locked)} · 仅可查看</div>` : ""
  const token = show(
    row.dir ? "目录详情" : "文件详情",
    `<div class="details-file">
    <span class="file-badge ${fileIcon(row)}">${icon(fileIcon(row), 27)}</span>
    <div class="grow"><h3>${name(row.name)}</h3><bdi>${name(row.path)}</bdi></div></div>
    ${previewable ? '<div id="preview" class="preview">正在准备预览…</div>' : ""}
    <button class="ask-about" data-action="ai-item" ${attr(row.id)}>${icon("spark", 17)} 询问 AI · 这是什么${row.dir ? "目录" : "文件"}？ ${icon("right", 15)}</button>
    <dl>${line("文件大小", bytes(row.size))}${line("占用空间", bytes(row.allocated))}
      ${row.dir ? line("直接子项", number(row.children)) : ""}
      ${line(row.dir ? "最近修改（含子项）" : "修改时间", date(row.modified, true))}
      ${line(row.dir ? "最近访问（含子项）" : "访问时间", date(row.accessed, true))}
    </dl>${locked}`,
    button("reveal", "显示位置", "open", "", attr(row.id)) +
      (row.dir ? button("folder", "进入目录", "folder", "", attr(row.id)) : "") +
      (!row.locked
        ? button(
            "detail-toggle",
            chosen ? "从清单移除" : "加入清单",
            chosen ? "remove" : "add",
            "primary",
            attr(row.id),
          )
        : ""),
  )
  if (!previewable) return
  try {
    const data = await invoke("preview", { generation: s.snapshot.generation, id: row.id })
    if (seq !== token || !dialog.open) return
    const box = dialog.querySelector("#preview")
    if (text) {
      const pre = document.createElement("pre")
      pre.textContent =
        new TextDecoder().decode(data) + (data.byteLength < row.size ? "\n…（只展示前 64 KiB）" : "")
      box.replaceChildren(pre)
    } else {
      const tag = mime.startsWith("image/") ? "img" : mime.startsWith("video/") ? "video" : "audio"
      const media = document.createElement(tag)
      const blob = new Blob([data], { type: mime })
      url = URL.createObjectURL(blob)
      if (tag !== "img") media.controls = true
      media.onerror = () => {
        box.textContent = "当前系统不支持此格式的预览"
      }
      media.src = url
      box.replaceChildren(media)
    }
  } catch (e) {
    if (seq === token && dialog.open) dialog.querySelector("#preview").textContent = String(e)
  }
}
