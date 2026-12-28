import test from "node:test"
import assert from "node:assert/strict"
import { sectors, radial, tiles, start, tau } from "../ui/geometry.js"
import { bytes, percent, safeName } from "../ui/common.js"
import { fileLine } from "../ui/views.js"

const example = {
  id: 0,
  name: "drive",
  value: 200,
  dir: true,
  count: 100,
  children: [
    {
      id: 1,
      name: "a",
      value: 120,
      dir: true,
      count: 2,
      children: [
        { id: 4, value: 80, dir: false },
        { id: 5, value: 40, dir: false },
      ],
    },
    { id: 2, name: "b", value: 45, dir: false },
    { id: 3, name: "c", value: 25, dir: false },
  ],
}

test("a truncated directory always accounts for its unrendered children", () => {
  const list = sectors(example)
  assert.equal(list.length, 4)
  assert.equal(list.at(-1).rest, true)
  assert.equal(list.at(-1).value, 10)
  assert.equal(
    list.reduce((n, item) => n + item.value, 0),
    example.value,
  )
})

test("the outer ring of each directory is strictly nested in its parent", () => {
  const arcs = radial(example)
  const top = arcs.filter((a) => a.level === 0)
  const sub = arcs.filter((a) => a.level === 1)
  assert.ok(Math.abs(top.reduce((s, a) => s + a.sweep, 0) - tau) < 1e-9)
  assert.equal(top[0].at, start)
  assert.equal(sub.length, 2)
  assert.ok(sub.every((a) => a.key === 1))
  assert.ok(Math.abs(sub.at(-1).at + sub.at(-1).sweep - top[0].at - top[0].sweep) < 1e-9)
  assert.equal(radial(example, 1).length, top.length)
})

test("every treemap tile is disjoint and area is proportional to size", () => {
  for (const [w, h] of [
    [100, 100],
    [700, 260],
    [440, 800],
  ]) {
    const layout = tiles(example, w, h)
    for (const [i, t] of layout.entries()) {
      assert.ok(Math.abs((t.w * t.h) / (w * h) - t.part.value / example.value) < 1e-9)
      for (const u of layout.slice(i + 1)) {
        const dx = Math.min(t.x + t.w, u.x + u.w) - Math.max(t.x, u.x)
        const dy = Math.min(t.y + t.h, u.y + u.h) - Math.max(t.y, u.y)
        assert.ok(dx < 1e-8 || dy < 1e-8)
      }
    }
  }
})

test("zero-sized and empty folders produce finite labels and empty geometry", () => {
  const empty = { id: 1, value: 0, count: 7, dir: true, children: [] }
  assert.deepEqual(radial(empty), [])
  assert.deepEqual(tiles(empty, 500, 400), [])
  assert.equal(bytes(0), "0 B")
  assert.equal(percent(0, 0), "0%")
  assert.equal(bytes(1024 ** 3), "1 GiB")
})

test("file names and paths cannot inject DOM nodes or reverse the displayed extension", () => {
  const label = 'a\u202e<img src=x onerror="bad()">'
  assert.equal(safeName(label).includes("\u202e"), false)
  const html = fileLine(
    { selected: new Set(), page: "search" },
    { id: 4, path: label, name: label, modified: 1, size: 2 },
  )
  assert.ok(!html.includes("<img"))
  assert.ok(!html.includes("\u202e"))
  assert.ok(html.includes("&lt;img"))
})

test("drilling in and out preserves sector order throughout the transition", async () => {
  const { boundary, radialMotion } = await import("../ui/geometry.js")
  const child = example.children[0]
  for (const [from, to, kind] of [
    [example, child, "down"],
    [child, example, "up"],
  ]) {
    const arcs = radial(to)
    const move = radialMotion(from, to, arcs)
    assert.equal(move.kind, kind)
    for (const p of [0, 0.15, 0.5, 0.86, 1]) {
      let edge = start
      for (const a of arcs.filter((x) => x.level === 0)) {
        const left = boundary(a.at, move, p),
          right = boundary(a.at + a.sweep, move, p)
        assert.ok(left >= edge - 1e-9 && right >= left && right <= start + tau + 1e-9)
        if (p === 1) assert.equal(left, a.at)
        edge = right
      }
    }
  }
})
