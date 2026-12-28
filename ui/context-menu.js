import { icon, safeName } from "./common.js"

let menu, origin
export function dismiss(restore = false) {
  if (!menu) return
  menu.remove()
  menu = null
  if (restore && origin?.isConnected) origin.focus({ preventScroll: true })
  origin = null
}
function openMenu(row, anchor, x, y) {
  dismiss()
  const id = Number(row.dataset.row)
  const main = row.querySelector(".entry-main")
  const locked = row.querySelector(".lock-tag")
  const selected = row.querySelector(".toggle-item")?.classList.contains("chosen")
  const name = main.querySelector("bdi").textContent
  const option = (action, glyph, label, disabled = false) =>
    `<button type="button" role="menuitem" data-action="${action}" data-value="${id}" tabindex="-1" ${disabled ? "disabled" : ""}>${icon(glyph, 16)}${safeName(label)}</button>`
  menu = document.createElement("div")
  menu.setAttribute("role", "menu")
  menu.setAttribute("aria-label", name)
  menu.id = "context"
  menu.innerHTML = `<small class="cut" dir="auto">${safeName(name)}</small>
    ${main.dataset.action === "folder" ? option("folder", "folder", "进入目录") : ""}
    ${option("details", "info", "查看详情")}
    ${option("reveal", "open", "在文件管理器中显示")}
    <hr>${option("ai-item", "spark", "询问 AI")}
    ${locked ? option("toggle", "lock", locked.title, true) : option("toggle", selected ? "remove" : "add", selected ? "从清单移除" : "加入清理清单")}`
  document.body.append(menu)
  const box = menu.getBoundingClientRect()
  menu.style.left = Math.max(8, x + box.width > innerWidth - 8 ? x - box.width : x) + "px"
  menu.style.top = Math.max(8, y + box.height > innerHeight - 8 ? y - box.height : y) + "px"
  menu.style.transformOrigin = `${x + box.width > innerWidth - 8 ? "right" : "left"} ${y + box.height > innerHeight - 8 ? "bottom" : "top"}`
  origin = anchor || main
  menu.querySelector("button").focus({ preventScroll: true })
}
function fromKeyboard(row, anchor) {
  const b = anchor.getBoundingClientRect()
  openMenu(row, anchor, Math.min(b.left + 26, innerWidth - 16), b.top + b.height * 0.65)
}
document.addEventListener("contextmenu", (e) => {
  const row = e.target.closest("[data-row]")
  if (!row) {
    if (!e.target.closest("input,textarea,.dlg-body")) e.preventDefault()
    return
  }
  e.preventDefault()
  if (e.clientX || e.clientY) openMenu(row, row.querySelector(".entry-main"), e.clientX, e.clientY)
  else fromKeyboard(row, row.querySelector(".entry-main"))
})
document.addEventListener(
  "keydown",
  (e) => {
    const row = e.target.closest("[data-row]")
    if (row && (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10"))) {
      e.preventDefault()
      fromKeyboard(row, e.target)
      return
    }
    if (!menu) return
    const buttons = [...menu.querySelectorAll("button:enabled")]
    const pos = buttons.indexOf(document.activeElement)
    const next = {
      ArrowDown: (pos + 1) % buttons.length,
      ArrowUp: (pos + buttons.length - 1) % buttons.length,
      Home: 0,
      End: buttons.length - 1,
    }
    if (e.key === "Escape" || e.key === "Tab") {
      e.stopImmediatePropagation()
      if (e.key === "Escape") e.preventDefault()
      dismiss(true)
    } else if (Object.hasOwn(next, e.key)) {
      e.preventDefault()
      buttons[next[e.key]].focus({ preventScroll: true })
    }
  },
  true,
)
document.addEventListener(
  "pointerdown",
  (e) => {
    if (menu && !menu.contains(e.target)) dismiss()
  },
  true,
)
document.addEventListener(
  "click",
  (e) => {
    if (menu?.contains(e.target)) dismiss(true)
  },
  true,
)
document.addEventListener("scroll", () => dismiss(), true)
window.addEventListener("blur", () => dismiss())
window.addEventListener("resize", () => dismiss())
