import type { Rect } from '../types.ts';
import { rng } from '../core/math.ts';
import { constantFrames, type Layer, type RGB, type Scenario, World } from './world.ts';

const WIDTH = 540, HEIGHT = 1200, TOP = 110, BOTTOM = 107, VIEW = HEIGHT - TOP - BOTTOM;
const PAGE: RGB = [255, 255, 255];

/** A chat thread: bubbles of many heights on both sides, a few centred timestamps. Each one is a rigid cell. */
function thread(seed: number): { world: World; cells: Rect[] } {
  const world = new World(WIDTH, 2700, PAGE), random = rng(seed), cells: Rect[] = [];
  let y = 30, side = 0, last = -1;
  while (y < world.height - 330) {
    if (random() < .1) {
      const width = 110 + Math.floor(random() * 90), r = { x: Math.floor((WIDTH - width) / 2), y, width, height: 16 };
      world.textLine(r.x, r.y + 1, r.width, Math.floor(random() * 1e6), [142, 142, 147], 1);
      cells.push(r);
      y += r.height + 24;
      last = -1;
      continue;
    }
    if (random() < .4) side = 1 - side;
    const width = 150 + Math.floor(random() * 230), x = side ? WIDTH - 12 - width : 12;
    const tall = random() < .08, picture = !tall && random() < .07;
    const lines = tall ? 9 + Math.floor(random() * 5) : 1 + Math.floor(random() * 5);
    const height = picture ? 150 + Math.floor(random() * 110) : 14 + 24 * lines;
    const r = { x, y: y + (side === last ? 8 : 22), width, height };
    world.fill(r, side ? [0, 122, 255] : [233, 233, 235]);
    if (picture) {
      world.picture({ x: r.x + 4, y: r.y + 4, width: r.width - 8, height: r.height - 8 }, Math.floor(random() * 1e9));
    } else {
      for (let line = 0; line < lines; line++) {
        const w = line === lines - 1 ? Math.floor((r.width - 24) * (.35 + random() * .6)) : r.width - 24;
        world.textLine(r.x + 12, r.y + 7 + 24 * line, w, Math.floor(random() * 1e6), side ? [236, 240, 255] : [20, 20, 24], 1.4);
      }
    }
    cells.push(r);
    y = r.y + r.height;
    last = side;
  }
  return { world, cells };
}

/** Rows of the thread from which `group` replaces the random cells, and where they end. */
const GROUP = { from: 870, to: 1600 };

/** A thread whose rows `GROUP.from..GROUP.to` hold, instead of random cells, a card cut by the opening rest's bottom
 *  edge (the viewport's height), then a timestamp, two bubbles shorter than a few strips, a second card and a bubble: a
 *  card whose top the rest showed and the cells below it, which only moving frames show (bc_ip4's link preview,
 *  2026-11-27). */
function grouped(seed: number): { world: World; cells: Rect[] } {
  const { world, cells } = thread(seed);
  const clash = cells.filter((c) => c.y < GROUP.to && c.y + c.height > GROUP.from);
  const top = Math.min(GROUP.from, ...clash.map((c) => c.y)), end = Math.max(GROUP.to, ...clash.map((c) => c.y + c.height));
  world.fill({ x: 0, y: top, width: WIDTH, height: end - top }, PAGE);
  const kept = cells.filter((c) => !clash.includes(c));
  const bubble = (r: Rect, right: boolean, lines: number, seed: number) => {
    world.fill(r, right ? [0, 122, 255] : [233, 233, 235]);
    for (let line = 0; line < lines; line++) {
      const w = line === lines - 1 ? Math.floor((r.width - 24) * .6) : r.width - 24;
      world.textLine(r.x + 12, r.y + 7 + 24 * line, w, seed + line, right ? [236, 240, 255] : [20, 20, 24], 1.4);
    }
    kept.push(r);
  };
  const card = (r: Rect, seed: number) => {
    world.fill(r, [233, 233, 235]);
    world.picture({ x: r.x + 4, y: r.y + 4, width: r.width - 8, height: r.height - 8 }, seed);
    kept.push(r);
  };
  card({ x: 12, y: VIEW - 83, width: 300, height: 170 }, 90211);
  const stamp = { x: Math.floor((WIDTH - 150) / 2), y: 1094, width: 150, height: 16 };
  world.textLine(stamp.x, stamp.y + 1, stamp.width, 4417, [142, 142, 147], 1);
  kept.push(stamp);
  bubble({ x: WIDTH - 12 - 220, y: 1134, width: 220, height: 38 }, true, 1, 5501);
  bubble({ x: 12, y: 1194, width: 280, height: 62 }, false, 2, 6607);
  card({ x: WIDTH - 12 - 320, y: 1280, width: 320, height: 190 }, 77031);
  bubble({ x: 12, y: 1494, width: 260, height: 86 }, false, 3, 8803);
  return { world, cells: kept.sort((a, b) => a.y - b.y) };
}

/** Where the viewport's top sits on the thread in each frame, and the finger's height on screen while it touches. */
interface Gesture {
  scroll: number[];
  touch: (number | null)[];
}

function flick(rest: number): Gesture {
  const scroll: number[] = [], touch: (number | null)[] = [];
  let s = 0, t = 760, d = 55;
  const hold = (n: number, finger: number | null) => {
    for (let i = 0; i < n; i++) scroll.push(Math.round(s)), touch.push(finger);
  };
  hold(rest, null);
  for (const step of [10, 25, 40, 50, 55]) s += step, t -= step, scroll.push(s), touch.push(t);
  while (d >= .6) d *= .92, s += d, scroll.push(Math.round(s)), touch.push(t);
  hold(14, t);
  return { scroll, touch };
}

function drag(rest: number): Gesture {
  const scroll: number[] = [], touch: (number | null)[] = [];
  let s = 300, t = 620, d = -30;
  const move = (n: number, step: number) => {
    for (let i = 0; i < n; i++) s += step, t -= step, scroll.push(Math.round(s)), touch.push(t);
  };
  const hold = (n: number, finger: number | null) => {
    for (let i = 0; i < n; i++) scroll.push(Math.round(s)), touch.push(finger);
  };
  hold(rest, null);
  move(10, 28);
  hold(8, t);
  move(12, -30);
  while (Math.abs(d) >= .6) d *= .85, s += d, scroll.push(Math.round(s)), touch.push(t);
  hold(12, t);
  return { scroll, touch };
}

/** Rests, then drags the thread forward ever faster and lets it coast to a rest past the cells below the rest's edge,
 *  which are never seen at rest: steps ramp to 35 rows over 8 frames, hold for 10, ramp to 62 over 8 and decay by 8% a
 *  frame. The finger starts low on the screen and stops at its top edge. The cells far from it lag the most, up to 66 rows
 *  more than the cells near it, past the 41 rows a strip is looked for (`lag::search_rows`), while no step changes how far
 *  apart the cells are by more than 5 rows, which the poses' tracking follows. */
function carry(rest: number): Gesture {
  const scroll: number[] = [], touch: (number | null)[] = [];
  let s = 0, t = 600, v = 0;
  for (let i = 0; i < rest; i++) scroll.push(0), touch.push(null);
  for (const [to, n] of [[35, 8], [35, 10], [62, 8]]) {
    const from = v;
    for (let k = 1; k <= n; k++) v = from + (to - from) * k / n, s += v, t = Math.max(0, t - v), scroll.push(Math.round(s)), touch.push(t);
  }
  while (v >= .6) v *= .92, s += v, scroll.push(Math.round(s)), touch.push(t);
  for (let i = 0; i < 14; i++) scroll.push(Math.round(s)), touch.push(t);
  return { scroll, touch };
}

/** Rests, then drags the thread back towards its start ever faster, to cells the rest never showed, and turns there
 *  without stopping: the finger, low on the screen by then, flings it forward again past where it rested, and it coasts
 *  to a rest. The frame furthest back is the canvas's top, and its top cells, far from the finger, lag the most (bc_ip4,
 *  2026-11-27: at the turn, frame 69, its top card lags tens of rows). */
function turn(rest: number): Gesture {
  const scroll: number[] = [], touch: (number | null)[] = [];
  let s = 1000, t = 500;
  const move = (step: number) => (s += step, t -= step, scroll.push(Math.round(s)), touch.push(t));
  for (let i = 0; i < rest; i++) scroll.push(s), touch.push(null);
  for (const step of [-10, -25, -40, -50, -55, -55, -55, -55, -55, -55, 20, 50, 80, 90, 90]) move(step);
  for (let v = 90 * .9; v >= .6; v *= .9) s += v, scroll.push(Math.round(s)), touch.push(t);
  for (let i = 0; i < 14; i++) scroll.push(Math.round(s)), touch.push(t);
  return { scroll, touch };
}

/** Each cell hangs on a damped spring at its place in the thread. When the thread scrolls under a finger, a cell is
 *  pulled back by a share of the step that grows with its distance from the finger (a third at a viewport's height or
 *  more), and its spring then brings it back. A cell moves as a whole; only the distances between cells change. */
function lags(cells: Rect[], g: Gesture): number[][] {
  const lag = cells.map(() => 0), speed = cells.map(() => 0), out: number[][] = [];
  for (let f = 0; f < g.scroll.length; f++) {
    const step = f ? g.scroll[f] - g.scroll[f - 1] : 0, finger = g.touch[f];
    cells.forEach((c, i) => {
      if (finger !== null && step) {
        const y = c.y + c.height / 2 - g.scroll[f] + lag[i];
        lag[i] += step * .3 * Math.min(1, Math.abs(y - finger) / VIEW);
      }
      speed[i] += -.06 * lag[i] - .35 * speed[i];
      lag[i] += speed[i];
    });
    out.push(lag.map(Math.round));
  }
  return out;
}

/** The thread's row shown on screen row `row` of frame `f`: the lowest cell covering the row (a later cell is drawn over
 *  an earlier one it springs into), else the page between the cells around it. */
function rowSource(cells: Rect[], lag: number[], scroll: number, row: number): number {
  for (let i = cells.length - 1; i >= 0; i--) {
    const top = cells[i].y - scroll + lag[i];
    if (row >= top && row < top + cells[i].height) return row - top + cells[i].y;
  }
  let above = -1;
  for (let i = 0; i < cells.length; i++) if (cells[i].y - scroll + lag[i] <= row) above = i;
  const low = above < 0 ? 0 : cells[above].y + cells[above].height;
  const high = above + 1 < cells.length ? cells[above + 1].y - 1 : Infinity;
  const plain = row + scroll - (above < 0 ? 0 : lag[above]);
  return Math.max(low, Math.min(high, plain));
}

/** A chat thread whose bubbles spring behind the finger, as iMessage's do (two real recordings, 2026-11-30): rigid
 *  cells, distances between them that stretch while the thread starts, turns or slows down, and a thread at rest that is
 *  exactly the page. `flick` rests, is flung down once and coasts to a stop; `drag` rests, is dragged down, held, dragged
 *  back past where it rested, and comes to rest above it, so the page seen at rest is seen again while it springs.
 *  `moving`: the recording starts as the finger does, with no rest before the spring, as most recordings do. */
export function springThread(kind: 'flick' | 'drag' | 'carry' | 'turn', moving = false): Scenario {
  const rest = moving ? 1 : 14;
  const { world, cells } = kind === 'carry' ? grouped(2203) : thread(kind === 'flick' ? 4711 : kind === 'turn' ? 3301 : 1729);
  const g = kind === 'flick' ? flick(rest) : kind === 'drag' ? drag(rest) : kind === 'turn' ? turn(rest) : carry(rest);
  const lag = lags(cells, g), viewport = { x: 0, y: TOP, width: WIDTH, height: VIEW };
  const layer: Layer = {
    id: 'body',
    viewport,
    world,
    path: g.scroll.map((y) => ({ x: 0, y })),
    rowOffset: (row, f) => rowSource(cells, lag[f], g.scroll[f], row) - (g.scroll[f] + row),
    cells,
  };
  const header = new World(WIDTH, TOP, [249, 249, 249]), composer = new World(WIDTH, BOTTOM, [249, 249, 249]);
  header.textLine(210, 72, 120, 31, [20, 20, 24], 1.6);
  header.fill({ x: 250, y: 18, width: 40, height: 40 }, [160, 170, 190]);
  composer.stroke({ x: 60, y: 22, width: 460, height: 44 }, [200, 200, 205]);
  composer.textLine(80, 36, 90, 53, [150, 150, 156], 1.4);
  return {
    name: `spring-thread-${kind}${moving ? '-moving' : ''}`,
    description:
      (kind === 'flick'
        ? '对话气泡跟着手指像弹簧一样滞后：静止、快滑一次、减速停下。气泡本身不变形，只有气泡之间的距离在变。'
        : kind === 'drag'
        ? '对话气泡跟着手指像弹簧一样滞后：静止、往下拖、按住、拖回静止处以上再停下，静止时看过的页面在拖动时又看到一次。'
        : kind === 'carry'
        ? '对话气泡跟着手指像弹簧一样滞后：静止时一张卡片被视口下缘切开，接着越拖越快，再减速停在这组气泡之后；卡片下面的时间戳和气泡只在移动时看到。'
        : '对话气泡跟着手指像弹簧一样滞后：静止，往回拖到静止时没看到的气泡，不停顿就掉头往前甩，再减速停下；拖得最靠前的那一帧，顶上的气泡滞后最多。') +
      (moving ? '录屏一开始手指就在动，弹簧之前没有静止的帧。' : ''),
    width: WIDTH,
    height: HEIGHT,
    background: PAGE,
    layers: [layer],
    overlays: [header, composer].map((band, i) => ({
      id: i ? 'composer' : 'header',
      kind: 'fixed' as const,
      draw: (frame) => {
        const y = i ? HEIGHT - BOTTOM : 0;
        frame.data.set(band.data, y * WIDTH * 4);
        return [{ x: 0, y, width: WIDTH, height: band.height }];
      },
    })),
    frames: constantFrames(g.scroll.length, 60),
    settings: { analysisSize: 240 },
    // Measured, not targets: the poses chained through steps no translation explains leave the rest after the spring 1–3
    // rows from the rest before it, and the cells the two rests share are torn where they meet (docs/ARCHITECTURE.md
    // §七 "弹簧滞后"). The carry's cells below the opening rest's edge, seen only while it springs, come out torn (9 of
    // 22) or up to 35 rows from their neighbours' distance, and its final rest 72 rows from where the poses started. The
    // turn's cells come out torn (4 of 13) or up to 42 rows from their neighbours' distance.
    expect: {
      fragments: { body: 0 },
      // The carry's cells below the opening rest's edge are seen only while the thread springs: the video never shows how
      // far apart they rest, so it is judged by its cells.
      limitation: kind === 'carry' ? 'cells' : true,
      maxError: Infinity,
      status: 'complete',
      factor: 5,
      // Without a rest before the spring, nothing decides the page the frames placed through it disagree on: the flick
      // keeps 8 of its 11 cells but has twice the wrong pixels (the engine before frames out of place were told apart:
      // 5 cells, 128,109 wrong). The drag moving from its first frame, not a scenario because it is wrong on more than a
      // tenth of its pixels either way, keeps 5 of 10 cells with 131,098 wrong (before: 2 cells, 129,010 wrong).
      ...(moving
        ? { maxMissing: 540, maxMismatched: 89301, maxBrokenCells: 3, maxStray: 213064, maxCellGap: 2 }
        : kind === 'flick'
        ? { maxMissing: 540, maxMismatched: 46288, maxBrokenCells: 3, maxStray: 212076, maxCellGap: 3 }
        : kind === 'drag'
        ? { maxMissing: 1080, maxMismatched: 29342, maxProvisional: 1145, maxBrokenCells: 1, maxStray: 115166 }
        : kind === 'carry'
        ? { maxMismatched: 292027, maxInvented: 38880, maxBrokenCells: 9, maxStray: 275887, maxCellGap: 35 }
        : { maxMissing: 1080, maxMismatched: 94513, maxProvisional: 2268, maxBrokenCells: 4, maxStray: 189219, maxCellGap: 42 }),
      diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'SCALE_CHANGE_FRAGMENT', 'PROCESSING_ERROR'] },
    },
  };
}
