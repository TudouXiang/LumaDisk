import { bytes, color, escape, percent, size, safeName, shorten, clamp } from "./common.js"
import { tau, start, radial, tiles, radialMotion, boundary } from "./geometry.js"

export function reducedMotion() {
  return (
    document.documentElement.dataset.motion === "off" ||
    matchMedia("(prefers-reduced-motion: reduce)").matches
  )
}

function line(c, x, y, r, a, b, stroke, width, cap = "butt") {
  if (b <= a || width < 0.1) return
  c.beginPath()
  c.arc(x, y, r, a, b)
  c.lineWidth = width
  c.lineCap = cap
  c.strokeStyle = stroke
  c.stroke()
}
function sector(c, x, y, r, a, b, fill, width) {
  const inner = r - width / 2,
    outer = r + width / 2,
    sweep = b - a
  if (sweep <= 0 || inner <= 0) return
  const corner = Math.min(2.6, width * 0.17, inner * sweep * 0.21)
  if (corner < 0.9) {
    line(c, x, y, r, a, b, fill, width)
    return
  }
  const edge = (r, t) => [x + r * Math.cos(t), y + r * Math.sin(t)]
  const curve = (r, t, r2, t2) => c.quadraticCurveTo(...edge(r, t), ...edge(r2, t2))
  c.fillStyle = fill
  c.beginPath()
  c.arc(x, y, outer, a + corner / outer, b - corner / outer)
  curve(outer, b, outer - corner, b)
  c.lineTo(...edge(inner + corner, b))
  curve(inner, b, inner, b - corner / inner)
  c.arc(x, y, inner, b - corner / inner, a + corner / inner, true)
  curve(inner, a, inner + corner, a)
  c.lineTo(...edge(outer - corner, a))
  curve(outer, a, outer, a + corner / outer)
  c.closePath()
  c.fill()
}
function ticks(c, x, y, r, muted) {
  c.strokeStyle = muted
  c.lineWidth = 1
  c.beginPath()
  for (let i = 0; i < 100; i++) {
    const a = (i * tau) / 100
    const cos = Math.cos(a),
      sin = Math.sin(a)
    const delta = ((i % 5 === 0 ? 6 : 2.5) * r) / 188
    c.moveTo(x + cos * (r - delta), y + sin * (r - delta))
    c.lineTo(x + cos * r, y + sin * r)
  }
  c.stroke()
}
function roundTile(c, x, y, w, h, r) {
  const radius = Math.max(0, Math.min(r, w / 2, h / 2))
  c.beginPath()
  c.moveTo(x + radius, y)
  c.arcTo(x + w, y, x + w, y + h, radius)
  c.arcTo(x + w, y + h, x, y + h, radius)
  c.arcTo(x, y + h, x, y, radius)
  c.arcTo(x, y, x + w, y, radius)
  c.closePath()
}
function fit(c, text, width) {
  if (c.measureText(text).width <= width) return text
  let n = 0,
    m = text.length
  while (n < m) {
    const mid = Math.ceil((n + m) / 2)
    if (c.measureText(text.slice(0, mid) + "…").width < width) n = mid
    else m = mid - 1
  }
  return text.slice(0, n) + "…"
}

export class Chart {
  constructor(host, root, mode, { activate, hover, home, up, previous } = {}) {
    this.host = host
    this.root = root
    this.mode = mode
    this.activate = activate
    this.hover = hover
    this.home = home
    this.up = up
    this.started = performance.now()
    this.time = reducedMotion() ? 0 : mode === "drives" ? 650 : 370
    this.host.classList.toggle("rect", mode === "grid")
    this.host.innerHTML = `<canvas aria-hidden="true"></canvas>${mode === "grid" ? "" : '<button type="button" class="chart-center" tabindex="-1"></button>'}<div class="chart-tip" hidden></div>`
    this.canvas = host.firstElementChild
    this.ctx = this.canvas.getContext("2d")
    this.center = host.querySelector(".chart-center")
    this.tip = host.querySelector(".chart-tip")
    this.arcs = radial(root, mode === "donut" ? 1 : 3)
    this.motion = radialMotion(previous, root, this.arcs)
    if (this.motion && this.time) this.time = this.motion.kind === "same" ? 200 : 310
    this.focus = null
    this.items = []
    this.frame = 0
    this.observer = new ResizeObserver(() => this.resize())
    this.observer.observe(host)
    this.refreshColors()
    this.resize()
    this.label()
    this.canvas.onpointermove = (e) => this.point(e)
    this.canvas.onpointerleave = () => this.highlight(null)
    this.canvas.onclick = (e) => {
      const hit = this.hit(e)
      if (hit) this.activate?.(hit.part)
    }
    if (this.center && up) {
      this.center.tabIndex = 0
      this.center.title = "返回上级"
      this.center.setAttribute("aria-label", "返回上级")
      this.center.onclick = up
      this.center.classList.add("clickable")
    }
  }
  refreshColors() {
    const style = getComputedStyle(this.host)
    const get = (v) => style.getPropertyValue("--" + v).trim()
    this.colors = {
      track: get("track"),
      muted: get("tick"),
      base: get("panel"),
      light: document.documentElement.dataset.theme === "light",
    }
    this.schedule()
  }
  resize() {
    const box = this.host.getBoundingClientRect()
    const w = (this.w = Math.max(1, box.width)),
      h = (this.h = Math.max(1, box.height))
    const d = Math.min(devicePixelRatio || 1, 2)
    this.canvas.width = Math.round(w * d)
    this.canvas.height = Math.round(h * d)
    this.ctx.setTransform(d, 0, 0, d, 0, 0)
    this.radius = Math.min(w, h) / 2
    if (this.mode === "grid") this.rects = tiles(this.root, w, h)
    if (this.center) {
      const factor = this.mode === "drives" ? 0.94 : this.mode === "donut" ? 1.16 : 0.84
      this.center.style.width = this.radius * factor + "px"
      this.center.style.setProperty("--r", this.radius.toFixed(2) + "px")
    }
    this.schedule()
  }
  schedule() {
    if (this.frame) return
    this.frame = requestAnimationFrame((t) => {
      this.frame = 0
      const p = this.time ? clamp((t - this.started) / this.time, 0, 1) : 1
      this.draw(1 - (1 - p) ** 4)
      if (p < 1) this.schedule()
    })
  }
  draw(progress) {
    const { ctx: c, w, h, mode, radius: r } = this
    c.clearRect(0, 0, w, h)
    this.items = []
    if (w < 5 || h < 5) return
    if (mode === "grid") this.treemap(progress)
    else if (mode === "drives") this.overview(w / 2, h / 2, r, progress)
    else this.rings(w / 2, h / 2, r, progress)
    c.globalAlpha = 1
  }
  overview(x, y, r, p) {
    const { ctx: c, colors, focus } = this
    const drives = this.root.children || []
    const visible = drives.slice(0, 5)
    if (drives.length > 5) {
      const remaining = drives.slice(4)
      visible[4] = {
        id: -1,
        total: remaining.reduce((s, d) => s + d.total, 0),
        value: remaining.reduce((s, d) => s + d.value, 0),
        name: "其他磁盘",
        rest: true,
      }
    }
    const count = Math.max(visible.length, 1)
    const step = r * (count === 1 ? 0.23 : 0.395 / count)
    const width = step * (count === 1 ? 0.81 : 0.77)
    const outer = r * 0.903
    const a = start + 0.052,
      b = start + tau - 0.052
    ticks(c, x, y, r * 0.986, colors.muted)
    if (!visible.length) line(c, x, y, outer - width / 2, a, b, colors.track, width, "round")
    visible.forEach((part, i) => {
      const mid = outer - width / 2 - step * i
      const on = focus?.key === part.id
      const amount = clamp(part.value / Math.max(part.total, 1), 0, 1)
      const gap = width / 2 / mid
      const from = a + gap,
        to = b - gap
      c.globalAlpha = 1
      line(c, x, y, mid, from, to, colors.track, width, "round")
      const shade = part.shade || color(i)
      const end = from + (to - from) * amount * p
      if (amount > 0 && end > from) {
        c.globalAlpha = focus && !on ? 0.42 : 1
        const g = c.createLinearGradient(x - r, y - r, x + r, y + r)
        g.addColorStop(0, shade)
        g.addColorStop(1, shade + "c9")
        line(c, x, y, mid, from, end, g, on ? width * 1.08 : width, "round")
        const px = x + mid * Math.cos(end),
          py = y + mid * Math.sin(end)
        c.fillStyle = shade
        c.beginPath()
        c.arc(px, py, width * 0.42, 0, tau)
        c.fill()
        c.fillStyle = colors.base
        c.beginPath()
        c.arc(px, py, width * 0.145, 0, tau)
        c.fill()
      }
      this.items.push({ key: part.id, part, mid, width: step, at: start, sweep: tau })
    })
    c.globalAlpha = 1
  }
  rings(x, y, r, p) {
    const { ctx: c, colors, focus, mode } = this
    const full = mode === "donut"
    const layers = Math.max(1, ...this.arcs.map((a) => a.level + 1))
    const inside = r * (full ? 0.65 : layers === 1 ? 0.62 : 0.48)
    const band = (r * 0.94 - inside) / layers
    ticks(c, x, y, r * 0.995, colors.muted)
    if (!this.arcs.length) {
      line(c, x, y, inside + band / 2, start, start + tau, colors.track, band * 0.85)
      return
    }
    for (const arc of this.arcs) {
      const { part, level, at, sweep, shade, key, index } = arc
      const mid = inside + band * (level + 0.5)
      const active = focus?.key === key
      const exact = focus?.part.id === part.id && Boolean(focus.part.rest) === Boolean(part.rest)
      const width = Math.max(2, band - (r > 145 ? 2.7 : 2))
      const left = boundary(at, this.motion, p),
        right = boundary(at + sweep, this.motion, p)
      const gap = Math.min(1.1 / mid, (right - left) * 0.13)
      const alpha = level === 0 ? 1 : level === 1 ? 0.85 - (index % 4) * 0.095 : 0.66 - (index % 3) * 0.09
      const opacity = focus && !active ? 0.28 : exact ? 1 : alpha
      c.globalAlpha = opacity
      const radius = mid * (0.96 + 0.04 * p) + (exact && level === layers - 1 ? 1.5 : 0)
      sector(c, x, y, radius, left + gap, right - gap, shade, width + (exact ? 1.1 : 0))
      this.items.push({ ...arc, at: left, sweep: right - left, mid: radius, width: band })
    }
    c.globalAlpha = 1
  }
  treemap(p) {
    const { ctx: c, rects, focus } = this
    for (const tile of rects || []) {
      const { part, x, y, w, h, shade, key } = tile
      if (w <= 3 || h <= 3) continue
      const on = focus?.key === key
      const gap = on ? 1 : 2.2
      const inset = (1 - p) * Math.min(w, h) * 0.035
      const a = x + gap + inset,
        b = y + gap + inset
      const width = w - 2 * (gap + inset),
        height = h - 2 * (gap + inset)
      if (width <= 1 || height <= 1) continue
      c.globalAlpha = (focus && !on ? 0.61 : 1) * p
      roundTile(c, a, b, width, height, Math.min(11, width * 0.09, height * 0.09))
      c.fillStyle = shade
      c.fill()
      if (w > 58 && h > 27) {
        const pad = Math.min(15, w * 0.08, h * 0.16)
        const font = clamp(Math.min(w * 0.083, h * 0.22), 11, 19)
        c.fillStyle = "#151b30"
        c.font = `600 ${font}px "Segoe UI", "PingFang SC","Microsoft YaHei", sans-serif`
        c.textBaseline = "top"
        c.fillText(fit(c, part.name, w - 2 * pad - 4), x + pad + 2, y + pad + 2)
        if (h > font + 2 * pad + 21 && w > 75) {
          c.font = `500 ${clamp(font * 0.85, 11, 15)}px "Segoe UI",sans-serif`
          c.fillText(fit(c, bytes(part.value), w - 2 * pad - 4), x + pad + 2, y + pad + font + 9)
        }
      }
      this.items.push(tile)
    }
  }
  hit(e) {
    const box = this.canvas.getBoundingClientRect()
    const a = e.clientX - box.left,
      b = e.clientY - box.top
    if (this.mode === "grid") {
      return this.items.find(({ x, y, w, h }) => a >= x && a < x + w && b >= y && b < y + h)
    }
    const x = a - this.w / 2,
      y = b - this.h / 2,
      r = Math.hypot(x, y)
    let theta = Math.atan2(y, x)
    if (theta < start) theta += tau
    return this.items.find(
      (i) => Math.abs(i.mid - r) < i.width / 2 && theta >= i.at && theta < i.at + i.sweep,
    )
  }
  point(e) {
    const hit = this.hit(e)
    this.highlight(hit ?? null)
    if (!hit) return
    if (this.mode === "grid") {
      const box = this.canvas.getBoundingClientRect()
      this.tip.style.left = clamp(e.clientX - box.left + 12, 4, this.w - this.tip.offsetWidth - 5) + "px"
      this.tip.style.top = clamp(e.clientY - box.top + 12, 4, this.h - this.tip.offsetHeight - 5) + "px"
    }
  }
  fromList(key) {
    const hit = key == null ? null : this.items.find((i) => i.key === key)
    this.highlight(hit ?? null, true)
  }
  highlight(hit, fromList = false) {
    if ((!hit && !this.focus) || (hit && hit.part === this.focus?.part)) return
    this.focus = hit
    this.canvas.style.cursor = hit ? "pointer" : ""
    if (!fromList) this.hover?.(hit?.key ?? null)
    this.label()
    if (hit && this.mode === "grid" && !fromList) {
      this.tip.innerHTML = `${safeName(shorten(hit.part.name, 33))}<br><b>${escape(bytes(hit.part.value))} · ${percent(hit.part.value, this.root.value)}</b>`
      this.tip.hidden = false
    } else this.tip.hidden = true
    this.schedule()
  }
  label() {
    if (!this.center) return
    const hit = this.focus?.part
    const item = hit || this.root
    const drives = this.mode === "drives"
    const label = hit ? shorten(hit.name, 16) : drives ? "已使用空间" : this.home ? "扫描总量" : "当前目录"
    const sub = drives
      ? `共 ${bytes(item.total)}`
      : hit
        ? `占 ${percent(hit.value, this.root.value)}`
        : `${item.count.toLocaleString("zh-CN")} 个项目`
    this.center.innerHTML = `<span class="center-label">${safeName(label)}</span>${size(item.value)}<span class="center-sub">${escape(sub)}</span>`
  }
  dispose() {
    this.observer.disconnect()
    cancelAnimationFrame(this.frame)
  }
}
