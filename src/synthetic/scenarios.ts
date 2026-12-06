import type { Point, Rect, RGBA } from '../types.ts';
import { rng } from '../core/math.ts';
import { springyThread, springyThreadPath } from './springy-thread.ts';
import { springThread } from './spring-thread.ts';
import {
  constantFrames,
  type Expectations,
  fillRGBA,
  type Layer,
  linearPath,
  makeWorld,
  type Overlay,
  type RGB,
  type Scenario,
  viewportAt,
  World,
} from './world.ts';
const expect = (partial: Partial<Expectations> = {}): Expectations => ({
  fragments: {},
  diagnostics: { present: [], absent: ['PROCESSING_ERROR', 'NONFINITE_POSE'] },
  maxError: 0,
  status: 'complete',
  ...partial,
});
/** `lift(index)`: rows the whole window, and the bar with it, has sprung upward at that frame (own_f's composer
 *  rises with its window); the page's path already includes it. */
function insetGlassFooter(path: Point[], fps: number, lift?: (index: number) => number): Scenario {
  const width = 384, height = 544;
  const world = makeWorld(width, 1900, 811, 'cards');
  const layer: Layer = { id: 'answer', world, viewport: { x: 0, y: 0, width, height }, path };
  const rect = { x: 6, y: 448, width: width - 12, height: 80 }, ink: RGB = [20, 21, 23];
  const barAt = (y: number) =>
    glassBar(
      'composer',
      { ...rect, y },
      () => layer,
      (band) => {
        for (const x of [8, 42, rect.width - 82, rect.width - 45]) {
          lineIcon(band, { x, y: 17, width: 26, height: 35 }, x + 91, ink);
        }
        band.textLine(8, 55, 110, 374, ink, 1.2);
        band.textLine(rect.width - 104, 55, 94, 972, ink, 1.2);
        band.stroke({ x: 0, y: 0, width: rect.width, height: rect.height }, [125, 127, 129]);
      },
      'bottom',
      [.23, .48],
    );
  const footer = barAt(rect.y);
  if (lift) {
    const lifted = new Map<number, Overlay>([[0, footer]]);
    const rest = footer.draw;
    footer.draw = (frame, index, time) => {
      const up = lift(index);
      if (!lifted.has(up)) lifted.set(up, barAt(rect.y - up));
      return up ? lifted.get(up)!.draw(frame, index, time) : rest(frame, index, time);
    };
  }
  // The fixed overlay oracle uses the stationary tail.
  footer.settled = path.length - 1;
  return {
    name: 'inset-glass-footer',
    width,
    height,
    description: '描边的玻璃输入栏浮在页底上方；滚到最远处后折返、停住。',
    background: [251, 250, 246],
    layers: [layer],
    frames: constantFrames(path.length, fps),
    overlays: [fixedBand('header', { x: 0, y: 0, width, height: 41 }, 97), footer],
    expect: expect({ fragments: { answer: 0 }, framedBands: [{ edge: 'bottom', height: height - rect.y, frame: 64 }] }),
  };
}

/** The inset footer's recording, stopped while the whole window still springs: in the last frames the bar is not where
 *  it rested, so the bar has to be read from an earlier view. */
function bouncedGlassFooter(fps: number): Scenario {
  const rest = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1248 }, { x: 0, y: 936 }, { x: 0, y: 936 }], [64, 16, 18]);
  const spring = [10, 20, 28, 32, 30, 26];
  const path = [...rest, ...spring.map((up) => ({ x: 0, y: 936 + up }))];
  const scene = insetGlassFooter(path, fps, (index) => index < rest.length ? 0 : spring[index - rest.length]);
  scene.name = 'bounced-glass-footer';
  scene.description = '描边的玻璃输入栏浮在页底上方；录屏停在整窗回弹的中途，最后几帧里输入栏不在原位。';
  // The bar's canvas is checked against the last frame that shows it at rest: it stops at the view the bar was read
  // from (`Region.until`), so the displaced bar of the last frames is not written into it.
  scene.overlays[1].settled = rest.length - 1;
  return scene;
}

/** A glass capsule narrower than half the screen and to one side of its centre, over the inset footer's page and
 *  path: a bar is read by its own proportions, not by the window's width. */
function narrowGlassCapsule(path: Point[], fps: number): Scenario {
  const scene = insetGlassFooter(path, fps);
  const width = scene.width, rect = { x: 16, y: 448, width: 160, height: 80 }, ink: RGB = [20, 21, 23];
  const footer = glassBar(
    'capsule',
    rect,
    () => scene.layers[0],
    (band) => {
      for (const x of [10, 44, rect.width - 70, rect.width - 36]) {
        lineIcon(band, { x, y: 22, width: 26, height: 35 }, x + 53, ink);
      }
      band.stroke({ x: 0, y: 0, width: rect.width, height: rect.height }, [125, 127, 129]);
    },
    'bottom',
    [.23, .48],
  );
  footer.settled = path.length - 1;
  scene.name = 'narrow-glass-capsule';
  scene.description = '比半个屏幕还窄、偏在一侧的描边玻璃胶囊浮在页底上方；滚到最远处后折返、停住。';
  scene.overlays = [fixedBand('header', { x: 0, y: 0, width, height: 41 }, 97), footer];
  return scene;
}

/** A rigid page scrolled to its end, past it and back, where it rests; a thumbnail near the end finishes loading during
 *  the bounce, so the resting view is its latest complete moment. A link status bubble (Chrome's, owner_1.53.20; hold_readme's
 *  hover underline) covers the thumbnail's left margin and the page beside it:
 *  - `from` 8: it appears only after the page has rested for 8 frames and stays to the end;
 *  - `from` −3, `leave`: it is already up when the page comes to rest and goes when the page scrolls away from the end;
 *  - `from` −3: it is already up when the page comes to rest and stays to the end. Every view of the page at rest has it,
 *    so it is the page's last state there, and it reaches the print (known limit, as before the rule this guards);
 *  - `pointer`: a text-selection I-beam instead of the bubble, beside the thumbnail from the rest's first frame; `from`
 *    frames later the mouse nudges it 8 px, within the same block, and it stays to the end.
 *  All but the third must not reach the print: a difference the rest did not arrive with, or that its block's later
 *  views do not keep, is a transient over the page, not the page's settled state. */
function restedHoverBubble(
  W: number,
  H: number,
  HEADER: number,
  from = 8,
  name = 'rested-hover-bubble',
  leave = false,
  pointer = false,
): Scenario {
  const world = makeWorld(W, 1400, 271, 'article');
  const path: Point[] = [];
  for (const y of [0, 0, 0, 40, 110, 200, 300, 400, 500, 600, 700, 790, 870, 930, 975, 1000]) path.push({ x: 0, y });
  for (const y of [1020, 1032, 1036, 1033, 1026, 1018, 1011, 1006, 1003, 1001]) path.push({ x: 0, y });
  const rest = path.length;
  for (let i = 0; i < (leave ? 12 : 24); i++) path.push({ x: 0, y: 1000 });
  const left = path.length;
  if (leave) {
    for (const y of [960, 900, 830, 770, 730, 705]) path.push({ x: 0, y });
    for (let i = 0; i < 12; i++) path.push({ x: 0, y: 700 });
  }
  // A thumbnail near the end finishes loading during the bounce: its final state is seen in a few moving frames and
  // then at rest, where the resting view is its latest and corroborated moment.
  const thumb = { x: 200, y: 1180, width: 150, height: 70 };
  world.patch(0, thumb, (w) => w.fill({ x: 0, y: 0, width: thumb.width, height: thumb.height }, [205, 207, 212]));
  world.patch(rest - 5, thumb, (w) => w.picture({ x: 0, y: 0, width: thumb.width, height: thumb.height }, 4243));
  const bubble: Overlay = {
    id: 'bubble',
    kind: 'dynamic',
    draw: (frame, index) => {
      if (index < rest + from || (leave && index >= left)) return [];
      const r = { x: 140, y: 236, width: 58, height: 52 };
      fillRGBA(frame, r, [44, 46, 52]);
      fillRGBA(frame, { x: r.x + 8, y: r.y + 22, width: 40, height: 6 }, [226, 228, 232]);
      return [r];
    },
  };
  const beam: Overlay = {
    id: 'pointer',
    kind: 'dynamic',
    draw: (frame, index) => {
      if (index < rest) return [];
      const [x, y] = [index < rest + from ? 177 : 185, 249];
      const parts = [{ x, y, width: 6, height: 2 }, { x: x + 2, y: y + 2, width: 2, height: 10 }, {
        x,
        y: y + 12,
        width: 6,
        height: 2,
      }];
      for (const r of parts) fillRGBA(frame, r, [22, 22, 22]);
      return parts;
    },
  };
  return {
    name,
    description: pointer
      ? '页面滚到底、越界弹回后停住，停住时文字光标就在缩略图左边，停了一会儿鼠标一碰，光标挪了几个像素，一直留到最后。'
      : leave
      ? '页面滚到底、越界弹回后停住，停住前链接气泡就已出现，页面离开底部时消失。'
      : from < 0
      ? '页面滚到底、越界弹回后停住，停住前链接气泡就已出现，一直留到最后。'
      : '页面滚到底、越界弹回后停稳，停了一会儿左下角才出现链接气泡，一直留到最后。',
    width: W,
    height: H,
    background: [226, 229, 234],
    layers: [{ id: 'body', viewport: { x: 0, y: HEADER, width: W, height: H - HEADER }, world, path, pageEdges: true }],
    overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 271), pointer ? beam : bubble],
    frames: constantFrames(path.length, 30),
    expect: expect({
      fragments: { body: 0 },
      diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
      // The bubble over the page at rest from the first frame of the rest to the last: 58 × 52 px.
      ...(from < 0 && !leave ? { maxContaminatedOverlay: 3016, maxContaminatedOverlayRecoverable: 3016 } : {}),
    }),
  };
}

/** The lower message lags the page during the outward drag. At rest its link
 *  clears the composer. An earlier, lower copy remains visible only during the bounce. */
function settledGlassThread(): Scenario {
  const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 800 }], [50]);
  for (const y of [816, 837, 855, 872, 880, 879, 876, 872, 865, 856, 844, 833, 824, 816, 810, 805, 801, 799, 798]) {
    path.push({ x: 0, y });
  }
  const settle = path.length - 1;
  for (let i = 0; i < 14; i++) path.push({ x: 0, y: 798 });
  const scene = insetGlassFooter(path, 60), world = scene.layers[0].world;
  const rect = { x: 42, y: 1090, width: 300, height: 250 };
  const ink: RGB = [10, 89, 215];
  const bubble = (w: World, y: number) => {
    w.fill({ x: 0, y: 0, width: rect.width, height: rect.height }, [251, 250, 246]);
    w.fill({ x: 9, y, width: 270, height: 110 }, [223, 225, 230]);
    w.paragraph(20, y + 10, 240, 3, 491);
    w.textLine(20, y + 75, 207, 793, ink);
    w.fill({ x: 20, y: y + 89, width: 207, height: 2 }, ink);
    w.fill({ x: 9, y: y + 108, width: 8, height: 8 }, [223, 225, 230]);
  };
  world.patch(0, rect, (w) => bubble(w, 94));
  // As the spring returns, several distinct page poses see the settled phase, while
  // the whole earlier bubble was observable below the eventual page edge.
  world.patch(settle - 7, rect, (w) => bubble(w, 57));
  scene.name = 'settled-glass-thread';
  scene.description = '末条气泡在回弹时越过输入栏边缘，停稳后链接和下划线与输入栏相接。';
  scene.expect = expect({
    fragments: { answer: 0 },
    framedBands: [{ edge: 'bottom', height: 96, frame: path.length - 1 }],
    // Known remainder, 66 pixels: three glyph pieces at the right end of the paragraph's last line (x 288–305), where
    // the bubble's move changes a few pixels a block. Reveal's sources for those blocks are frames 51–53 of the drag
    // (the earlier phase), not the moment at rest.
    framedEnding: {
      frame: path.length - 1,
      pageTop: 41,
      height: scene.height + path[settle].y - path[0].y,
      marker: ink,
      maxWrong: 66,
    },
  });
  return scene;
}

/** The lower material lags for five frames as the drag reverses. The same page,
 *  icons, outline and moving margin also exercise rigid travel and a short overlap. */
export function floatingThread(mode: 'spring' | 'rigid' | 'thin' = 'spring'): Scenario {
  const path = springyThreadPath().map(({ y }) => ({ x: 0, y: Math.round(y * .65) }));
  if (mode === 'thin') {
    // Jump two card heights. Only 71 of the 407 owned page rows remain in common.
    const end = path[path.length - 1].y + 2 * 168;
    for (let i = 0; i < 8; i++) path.push({ x: 0, y: end });
  }
  const scene = insetGlassFooter(path, 60), layer = scene.layers[0];
  if (mode === 'spring') {
    // The majority of the page, including the material under the glass, lags the drag on reversal.
    // Use its trajectory as the rigid reference. The upper rows still follow the drag.
    const lag = path.map((p, i) => i >= 19 && i <= 23 ? -Math.round((p.y - path[i - 1].y) * .26) : 0);
    layer.path = path.map((p, i) => ({ x: p.x, y: p.y + lag[i] }));
    layer.rowOffset = (y, i) => y <= scene.height * .44 ? -lag[i] : 0;
  }
  scene.name = 'springy-glass-thread';
  scene.description = '拖动中途反向，页面上下两部分短暂不同步；同一条浮动输入栏始终遮住正文。';
  scene.expect = expect({ fragments: { answer: 0 } });
  return scene;
}

/** Pre-rendered static band drawn identically in every frame (status bar, toolbar, tab bar, sticky header). */
export function fixedBand(id: string, rect: Rect, seed: number, colour: RGB = [38, 59, 51], ink: RGB = [250, 249, 242]): Overlay {
  const band = new World(rect.width, rect.height, colour);
  band.textLine(18, Math.max(4, Math.round(rect.height / 2) - 9), Math.min(220, rect.width - 60), seed, ink, 1.2);
  for (let k = 0; k < 4; k++) {
    band.fill(
      { x: rect.width - 40 - k * 28, y: Math.round(rect.height / 2) - 6, width: 12, height: 12 },
      [[214, 136, 112], [203, 211, 197], [250, 249, 242], [120, 160, 140]][k] as RGB,
    );
  }
  return {
    id,
    kind: 'fixed',
    draw: (frame: RGBA) => {
      for (let y = 0; y < rect.height; y++) {
        frame.data.set(
          band.data.subarray(y * rect.width * 4, (y + 1) * rect.width * 4),
          ((rect.y + y) * frame.width + rect.x) * 4,
        );
      }
      return [rect];
    },
  };
}
export function floatingButton(rect: Rect): Overlay {
  return {
    id: 'fab',
    kind: 'fixed',
    draw: (frame) => {
      fillRGBA(frame, rect, [207, 103, 80]);
      fillRGBA(frame, { x: rect.x + 10, y: rect.y + rect.height / 2 - 2, width: rect.width - 20, height: 4 }, [255, 255, 255]);
      fillRGBA(frame, { x: rect.x + rect.width / 2 - 2, y: rect.y + 10, width: 4, height: rect.height - 20 }, [255, 255, 255]);
      return [rect];
    },
  };
}
/** Mouse pointer moving in screen space: small, dynamic, never page content. */
export function cursor(path: (index: number) => Point): Overlay {
  return {
    id: 'cursor',
    kind: 'dynamic',
    draw: (frame, index) => {
      const p = path(index), r = { x: p.x, y: p.y, width: 10, height: 16 };
      for (let y = 0; y < 16; y++) {
        fillRGBA(
          frame,
          { x: p.x, y: p.y + y, width: Math.max(1, Math.min(10, Math.round(y * .7))), height: 1 },
          y % 3 ? [20, 20, 20] : [255, 255, 255],
        );
      }
      return [r];
    },
  };
}
export function toast(rect: Rect, from: number, to: number): Overlay {
  return {
    id: 'toast',
    kind: 'dynamic',
    draw: (frame, index) => {
      if (index < from || index >= to) return [];
      fillRGBA(frame, rect, [40, 40, 44]);
      fillRGBA(frame, { x: rect.x + 12, y: rect.y + rect.height / 2 - 3, width: rect.width - 24, height: 6 }, [230, 230, 220]);
      return [rect];
    },
  };
}
/** Scrollbar thumb: screen-space, position derived from page offset. */
export function scrollbar(layer: () => Layer, side = 'right'): Overlay {
  return {
    id: 'scrollbar',
    kind: 'dynamic',
    draw: (frame, index) => {
      const l = layer(),
        v = l.viewport,
        t = l.path[index].y / Math.max(1, l.world.height - v.height),
        thumb = Math.max(24, Math.round(v.height * v.height / l.world.height)),
        r = { x: side === 'right' ? v.x + v.width - 8 : v.x + 2, y: v.y + Math.round(t * (v.height - thumb)), width: 6, height: thumb };
      fillRGBA(frame, r, [150, 150, 150]);
      return [r];
    },
  };
}
export function blinkingCaret(rect: Rect, period = 8): NonNullable<Layer['dynamics']>[number] {
  return {
    rect,
    draw: (scratch, frame) => {
      if (Math.floor(frame / period) % 2 === 0) scratch.fill({ x: 0, y: 0, width: rect.width, height: rect.height }, [20, 20, 20]);
    },
  };
}
export function liveCounter(rect: Rect, every = 10): NonNullable<Layer['dynamics']>[number] {
  return {
    rect,
    draw: (scratch, frame) => {
      scratch.fill({ x: 0, y: 0, width: rect.width, height: rect.height }, [255, 255, 255]);
      const n = Math.floor(frame / every);
      for (let d = 0; d < 5; d++) {
        const digit = Math.floor(n / 10 ** d) % 10;
        scratch.fill({ x: rect.width - 14 - d * 14, y: 4, width: 10, height: rect.height - 8 }, [30 + digit * 20, 60, 90 + digit * 10]);
        scratch.fill({ x: rect.width - 12 - d * 14, y: 6 + digit, width: 6, height: 3 }, [255, 255, 255]);
      }
    },
  };
}
export function animatedWidget(rect: Rect): NonNullable<Layer['dynamics']>[number] {
  return {
    rect,
    draw: (scratch, _frame, time) => {
      scratch.fill({ x: 0, y: 0, width: rect.width, height: rect.height }, [31, 57, 66]);
      const cx = Math.round(rect.width / 2 + Math.sin(time * 6) * (rect.width / 2 - 20));
      scratch.fill({ x: cx - 12, y: rect.height / 2 - 12, width: 24, height: 24 }, [230, 191, 101]);
    },
  };
}
export function playingVideo(rect: Rect, seed: number): NonNullable<Layer['dynamics']>[number] {
  return { rect, draw: (scratch, frame) => scratch.picture({ x: 0, y: 0, width: rect.width, height: rect.height }, seed + frame * 7919) };
}
export function jitter(path: Point[], seed: number, amplitude = 1, every = 3): Point[] {
  const random = rng(seed);
  return path.map((p, i) =>
    i % every === 1 ? { x: p.x + Math.round((random() - .5) * 2 * amplitude), y: p.y + Math.round((random() - .5) * 2 * amplitude) } : p
  );
}
/** A translucent bar pinned to the screen (iOS tab bar, input bar, glass navigation bar): the page scrolling under it
 *  shows through blurred and washed out, and the bar's own icons and labels sit on top, opaque. `layer`'s world
 *  continues past its viewport under the bar, so what shows through is the page beyond the viewport's edge. Nothing
 *  seen through the glass is page content the print should hold. Like iOS 26's glass and its scroll edge effect, the
 *  bar shows the page least at the screen's edge (`edge`) and ever more clearly towards the page: `showEdge` of the
 *  blurred page at the screen's edge, rising with the square of the distance to `showInner` at the bar's inner edge
 *  (on new_ip_3 and new_ip_9 the rows under the status bar follow the page far less often than the page's own rows). */
export function glassBar(
  id: string,
  rect: Rect,
  layer: () => Layer,
  ink: (band: World) => void,
  edge: 'top' | 'bottom',
  [showEdge, showInner]: [number, number],
  tint: RGB = [246, 246, 248],
): Overlay {
  const INK_KEY: RGB = [1, 2, 3], RADIUS = 7;
  const marks = new World(rect.width, rect.height, INK_KEY);
  ink(marks);
  const show = Array.from({ length: rect.height }, (_, y) => {
    const t = (edge === 'top' ? y : rect.height - 1 - y) / Math.max(1, rect.height - 1);
    return showEdge + (showInner - showEdge) * t * t;
  });
  const pw = rect.width + 2 * RADIUS, ph = rect.height + 2 * RADIUS;
  return {
    id,
    kind: 'fixed',
    // Content keeps moving under the glass, so the band never settles: its canvas keeps frame 0 (as `live-bar`).
    settled: 0,
    draw: (frame, index) => {
      const l = layer(), v = viewportAt(l, index), p = l.path[index], data = l.world.at(index), ww = l.world.width;
      // The page under the bar and RADIUS around it, then a separable box blur.
      const src = new Float32Array(pw * ph * 3);
      for (let y = 0; y < ph; y++) {
        const wy = p.y + rect.y - RADIUS + y - v.y;
        for (let x = 0; x < pw; x++) {
          const wx = p.x + rect.x - RADIUS + x - v.x, o = (y * pw + x) * 3;
          if (wx < 0 || wy < 0 || wx >= ww || wy >= l.world.height) {
            src[o] = 251, src[o + 1] = 250, src[o + 2] = 246;
            continue;
          }
          const i = (wy * ww + wx) * 4;
          src[o] = data[i], src[o + 1] = data[i + 1], src[o + 2] = data[i + 2];
        }
      }
      // Both passes keep a running sum along the line instead of adding the whole window at each pixel; no sum rounds
      // (whole numbers across; down, every value is a multiple of 2^-27 below 256), so the result is the same.
      const tmp = new Float32Array(pw * ph * 3), down = new Float64Array(rect.width * rect.height * 3), k = 2 * RADIUS + 1;
      for (let y = 0; y < ph; y++) {
        for (let c = 0; c < 3; c++) {
          const at = (x: number) => src[(y * pw + x) * 3 + c];
          let s = 0;
          for (let d = 0; d < k; d++) s += at(d);
          for (let x = RADIUS; x < pw - RADIUS; x++) {
            if (x > RADIUS) s += at(x + RADIUS) - at(x - RADIUS - 1);
            tmp[(y * pw + x) * 3 + c] = s / k;
          }
        }
      }
      for (let x = 0; x < rect.width; x++) {
        for (let c = 0; c < 3; c++) {
          const at = (y: number) => tmp[(y * pw + x + RADIUS) * 3 + c];
          let s = 0;
          for (let d = 0; d < k; d++) s += at(d);
          for (let y = 0; y < rect.height; y++) {
            if (y) s += at(y + k - 1) - at(y - 1);
            down[(y * rect.width + x) * 3 + c] = s;
          }
        }
      }
      for (let y = 0; y < rect.height; y++) {
        for (let x = 0; x < rect.width; x++) {
          const m = (y * rect.width + x) * 4, o = ((rect.y + y) * frame.width + rect.x + x) * 4;
          if (marks.data[m] !== INK_KEY[0] || marks.data[m + 1] !== INK_KEY[1] || marks.data[m + 2] !== INK_KEY[2]) {
            frame.data[o] = marks.data[m], frame.data[o + 1] = marks.data[m + 1], frame.data[o + 2] = marks.data[m + 2];
            continue;
          }
          for (let c = 0; c < 3; c++) {
            frame.data[o + c] = Math.round(tint[c] * (1 - show[y]) + (down[(y * rect.width + x) * 3 + c] / k) * show[y]);
          }
        }
      }
      return [rect];
    },
  };
}
/** The marks of a phone's status bar that stay put in every frame of the iPhone recordings: the time at the left,
 *  the Dynamic Island (a black pill) in the middle, signal bars, Wi-Fi and battery at the right. */
export function statusMarks(band: World, width: number, seed: number, ink: RGB): void {
  band.textLine(28, 12, 34, seed, ink, 1.3);
  band.fill({ x: Math.round(width / 2) - 60, y: 10, width: 120, height: 34 }, [0, 0, 0]);
  for (let k = 0; k < 4; k++) band.fill({ x: width - 98 + k * 5, y: 26 - 3 * k, width: 3, height: 4 + 3 * k }, ink);
  for (let k = 0; k < 3; k++) band.fill({ x: width - 72 + 3 * k, y: 17 + 4 * k, width: 16 - 6 * k, height: 2 }, ink);
  band.stroke({ x: width - 48, y: 17, width: 25, height: 12 }, ink);
  band.stroke({ x: width - 47, y: 18, width: 23, height: 10 }, ink);
  band.fill({ x: width - 45, y: 20, width: 15, height: 6 }, ink);
  band.fill({ x: width - 22, y: 21, width: 2, height: 4 }, ink);
}
/** A bar's line icon (an SF Symbol): a 2 px outline with a few seeded strokes inside, not a flat block. */
export function lineIcon(band: World, r: Rect, seed: number, ink: RGB): void {
  const random = rng(seed);
  band.stroke(r, ink);
  band.stroke({ x: r.x + 1, y: r.y + 1, width: r.width - 2, height: r.height - 2 }, ink);
  for (let k = 0; k < 3; k++) {
    const at = .25 + random() * .5, span = .3 + random() * .4;
    if (random() < .5) {
      band.fill({ x: r.x + 4, y: r.y + Math.round(at * r.height), width: Math.round(span * (r.width - 8)), height: 2 }, ink);
    } else {
      band.fill({ x: r.x + Math.round(at * r.width), y: r.y + 4, width: 2, height: Math.round(span * (r.height - 8)) }, ink);
    }
  }
}
/** A schematic street map: flat land-use blocks, parks and water cut by white roads of several widths, with a few
 *  place labels. Little texture away from the roads, as on a vector map. */
export function mapWorld(width: number, height: number, seed: number): World {
  const world = new World(width, height, [236, 233, 225]), random = rng(seed);
  for (let k = 0; k < 60; k++) {
    const w = 60 + Math.floor(random() * 260), h = 60 + Math.floor(random() * 260), roll = random();
    world.fill(
      { x: Math.floor(random() * width), y: Math.floor(random() * height), width: w, height: h },
      roll < .2 ? [197, 226, 187] : roll < .3 ? [170, 205, 238] : roll < .65 ? [242, 239, 233] : [228, 224, 216],
    );
  }
  for (let k = 0; k < 16; k++) {
    const thick = [4, 6, 10, 14][Math.floor(random() * 4)], at = Math.floor(random() * (k % 2 ? width : height));
    const road: RGB = thick >= 14 ? [252, 221, 140] : [255, 255, 255];
    if (k % 2) {
      world.fill({ x: at, y: 0, width: thick, height }, road);
    } else {
      world.fill({ x: 0, y: at, width, height: thick }, road);
    }
  }
  for (let k = 0; k < 5; k++) {
    // Diagonal avenues so the street grid is not a pure lattice.
    const x0 = Math.floor(random() * width), slope = (random() - .5) * 1.6, thick = 5 + Math.floor(random() * 5);
    for (let y = 0; y < height; y++) world.fill({ x: Math.round(x0 + slope * y), y, width: thick, height: 1 }, [255, 255, 255]);
  }
  for (let k = 0; k < 24; k++) {
    world.textLine(
      Math.floor(random() * (width - 120)),
      Math.floor(random() * (height - 20)),
      40 + random() * 80,
      Math.floor(random() * 1e6),
      [92, 98, 104],
      .9,
    );
  }
  for (let k = 0; k < 10; k++) {
    // Map pins: small saturated discs (squares here).
    const x = Math.floor(random() * width), y = Math.floor(random() * height);
    world.fill({ x, y, width: 12, height: 12 }, [[219, 68, 55], [66, 133, 244], [15, 157, 88], [244, 160, 0]][k % 4] as RGB);
  }
  return world;
}
export const SCENARIO_NAMES = [
  'traversal',
  'vertical',
  'horizontal',
  'diagonal',
  'fling',
  'revisit',
  'panes',
  'gap',
  'dynamic',
  'lazy-load',
  'zoom',
  'blank',
  'repeated-list',
  'repeated-list-reversal',
  'comic',
  'phone',
  'vfr',
  'retina',
  'factor4',
  'geometry-change',
  'toolbar-collapse',
  'chrome-everything',
  'glimpse',
  'menu-bar',
  'live-bar',
  'overscroll',
  'large-title-collapse',
  'glass-tab-bar',
  'glass-tall-header',
  'sticky-toc-later',
  'hover-card-grow',
  'map-pan-chips',
  'header-lag-collapse',
  'minimap-thumb',
  'thumb-beside-page',
  'thumb-beside-margin',
  'sticky-toc-fade',
  'sticky-toc-duty-25',
  'sticky-toc-duty-31',
  'sticky-toc-duty-40',
  'sticky-toc-title',
  'edge-arc-turn',
  'overscroll-sideways',
  'scroll-back-cards',
  'map-sheet-corners',
  'springy-thread',
  'springy-glass-thread',
  'inset-glass-footer',
  'narrow-glass-capsule',
  'bounced-glass-footer',
  'large-title-buttons',
  'settled-glass-thread',
  'rested-hover-bubble',
  'rested-hover-bubble-leaves',
  'rested-hover-bubble-early',
  'rested-pointer-nudge',
  'margin-under-bar',
  'pan-under-bar',
  'light-toolbar-collapse',
  'toolbar-returns',
  'spring-thread-flick',
  'spring-thread-drag',
  'spring-thread-flick-moving',
  'spring-thread-carry',
  'spring-thread-turn',
] as const;
export type ScenarioName = typeof SCENARIO_NAMES[number];
/** Nested scrolling, which the engine does not reconstruct yet (docs/ARCHITECTURE.md §九): a scroll box that moves
 *  with its page, a narrow pane scrolling beside a wide still one inside a panning layout (own_a), a pane that
 *  scrolls in only a few frames (the stationary-region rule's known limitation, §十), and a carousel that skips ahead,
 *  which is found as a container and given up (new_ip_8). Not in the catalogue: their
 *  layers share one engine region, which the per-layer pixel checks cannot express. `tests/unit/nested-scroll.test.ts`
 *  measures them and guards what they show today. */
export const NESTED_SCENARIO_NAMES = [
  'nested-scroll-box',
  'pane-majority',
  'pane-majority-revisit',
  'pane-rare-scroll',
  'carousel-jumps',
] as const;
/** Deterministic recordings with exact ground truth. Each one isolates a behaviour named in the requirements. */
export function buildScenario(name: ScenarioName | string): Scenario {
  const W = 640, H = 448, HEADER = 48, bodyViewport = { x: 0, y: HEADER, width: W, height: H - HEADER };
  const frames = (n: number, fps = 30) => constantFrames(n, fps);
  const body = (world: World, path: Point[], extra: Partial<Layer> = {}): Layer => ({
    id: 'body',
    viewport: bodyViewport,
    world,
    path,
    ...extra,
  });
  switch (name) {
    case 'traversal': {
      const world = makeWorld(1400, 2200, 11, 'cards', 3);
      const path = linearPath([
        { x: 0, y: 0 },
        { x: 0, y: 350 },
        { x: 210, y: 560 },
        { x: 370, y: 240 },
        { x: 140, y: 160 },
        { x: 0, y: 0 },
        { x: 0, y: 350 },
        { x: 280, y: 540 },
      ], [13, 11, 13, 9, 8, 13, 13]);
      path.splice(24, 0, path[24], path[24], path[24], path[24], path[24]);
      return {
        name,
        description: '二维非单调移动、暂停、回访，固定顶部栏。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 5)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0, header: 0 },
          diagnostics: {
            present: ['AUTOMATIC_LAYER_MASK'],
            absent: ['UNPLACED_FRAGMENT', 'SCALE_CHANGE_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'],
          },
        }),
      };
    }
    case 'vertical': {
      const world = makeWorld(900, 3200, 21, 'article');
      let path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 900 }, { x: 0, y: 700 }, { x: 0, y: 1900 }, { x: 0, y: 2600 }], [30, 6, 20, 14]);
      path.splice(12, 0, path[12], path[12], path[12]);
      path = jitter(path, 3, 1, 4);
      return {
        name,
        description: '纵向滚动：非恒定速度、暂停、手抖、方向反转。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 6)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] } }),
      };
    }
    case 'horizontal': {
      const world = makeWorld(3000, 600, 31, 'cards', 6);
      const path = linearPath([{ x: 0, y: 40 }, { x: 1200, y: 40 }, { x: 900, y: 40 }, { x: 2300, y: 40 }], [28, 6, 24]);
      return {
        name,
        description: '横向移动与回退。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 7)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] } }),
      };
    }
    case 'diagonal': {
      const world = makeWorld(1600, 1600, 41, 'article', 2);
      const path = linearPath([{ x: 0, y: 0 }, { x: 700, y: 900 }, { x: 900, y: 300 }, { x: 200, y: 1000 }], [26, 14, 22]);
      return {
        name,
        description: '斜向与奇数位移。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 8)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] } }),
      };
    }
    case 'fling': {
      const world = makeWorld(900, 4000, 51, 'article');
      const path: Point[] = [{ x: 0, y: 0 }];
      const steps = [
        40,
        90,
        160,
        230,
        230,
        200,
        140,
        70,
        20,
        5,
        0,
        0,
        -30,
        -120,
        -220,
        -220,
        -160,
        -60,
        0,
        0,
        250,
        250,
        250,
        250,
        180,
        90,
        30,
        0,
      ];
      for (const s of steps) {
        path.push({ x: 0, y: Math.max(0, path[path.length - 1].y + s) });
      }
      return {
        name,
        description: '高速 fling、加减速、方向反转；部分内容只出现 1–2 帧。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 9)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] } }),
      };
    }
    case 'revisit': {
      const world = makeWorld(900, 2600, 61, 'article');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1500 }, { x: 0, y: 0 }, { x: 0, y: 1500 }], [30, 30, 30]);
      return {
        name,
        description: '同一区域反复经过三次；内容只能出现一次。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 10)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] } }),
      };
    }
    case 'panes': {
      const left = makeWorld(318, 2400, 71, 'cards'), right = makeWorld(318, 2600, 72, 'article');
      const n = 75, lp: Point[] = [], rp: Point[] = [];
      for (let i = 0; i < n; i++) {
        lp.push({ x: 0, y: i < 35 ? i * 8 : 280 - (i - 35) * 5 });
        rp.push({ x: 0, y: i < 20 ? 0 : (i - 20) * 7 });
      }
      const divider: Overlay = {
        id: 'divider',
        kind: 'fixed',
        draw: (frame) => {
          const r = { x: 318, y: HEADER, width: 4, height: H - HEADER };
          fillRGBA(frame, r, [57, 67, 55]);
          return [r];
        },
      };
      return {
        name,
        description: '两个独立滚动的 pane，各自的位移轨迹。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [{ id: 'left', viewport: { x: 0, y: HEADER, width: 318, height: H - HEADER }, world: left, path: lp }, {
          id: 'right',
          viewport: { x: 322, y: HEADER, width: 318, height: H - HEADER },
          world: right,
          path: rp,
        }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 11), divider],
        frames: frames(n),
        expect: expect({
          fragments: { left: 0, right: 0 },
          diagnostics: { present: ['MULTIPLE_SCROLL_LAYERS'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'nested-scroll-box':
    case 'carousel-jumps': {
      // A scroll box inside an article (13% of the body viewport): it moves with the page, and while the page stands
      // still for 30 frames only the box scrolls. The box's screen rectangle is the page's rectangle for it moved by
      // the page path and clipped to the body viewport, so its pose is the page's translation plus its own scroll.
      const page = makeWorld(900, 2400, 301, 'article'), inner = makeWorld(320, 1400, 302, 'cards');
      const box = { x: 160, y: 900, width: 320, height: 110 };
      page.fill(box, [236, 236, 230]);
      page.stroke({ x: box.x - 2, y: box.y - 2, width: box.width + 4, height: box.height + 4 }, [120, 126, 118]);
      const pagePath: Point[] = [], viewports: Rect[] = [], boxPath: Point[] = [];
      const bottom = bodyViewport.y + bodyViewport.height;
      for (let i = 0; i < 90; i++) {
        // carousel-jumps: the box scrolls by itself for 15 frames, skips 400 rows ahead (more than three times what it
        // shows) and scrolls on, so its own run is two pieces.
        const jumps = name === 'carousel-jumps';
        const p = { x: 0, y: i < 35 ? i * 20 : i < 65 ? 700 : 700 + (i - 65) * 16 },
          scroll = i < 35 ? 0 : jumps ? (i < 50 ? (i - 35) * 20 : i < 65 ? 700 + (i - 50) * 20 : 980) : i < 65 ? (i - 35) * 20 : 600;
        const top = bodyViewport.y + box.y - p.y,
          y0 = Math.max(bodyViewport.y, Math.min(bottom, top)),
          y1 = Math.max(y0, Math.min(bottom, top + box.height));
        pagePath.push(p);
        viewports.push({ x: box.x - p.x, y: y0, width: box.width, height: y1 - y0 });
        boxPath.push({ x: 0, y: scroll + y0 - top });
      }
      return {
        name,
        description: name === 'carousel-jumps'
          ? '长文里的轮播跟着页面走；页面停住时它自己滚一段，一下跳出很远，再接着滚。'
          : '长文里的内嵌滚动框跟着页面走；页面停住时只有它自己滚。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(page, pagePath), { id: 'box', parent: 'body', viewport: viewports[40], viewports, world: inner, path: boxPath }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 31)],
        frames: frames(pagePath.length),
        expect: expect({ fragments: { body: 0, box: 0 } }),
      };
    }
    case 'pane-majority':
    case 'pane-majority-revisit': {
      // own_a's shape: a two-pane layout wider than the screen (a pinch-zoomed page). The view starts on the narrow
      // right pane and pans down, pans left until the wide left pane fills two thirds of it, the right pane alone
      // scrolls 320 px, then the view pans back right and up over what it saw first. In the `-revisit` variant the
      // right pane is as wide as the screen and the view starts and ends on it alone, so the revisits at the end see
      // only the right pane, 320 px from where a region that missed its scroll would put it (own_a's 1635 px).
      const revisit = name === 'pane-majority-revisit', LEFT = 420, RIGHT = revisit ? 640 : 480, ON_RIGHT = revisit ? LEFT : 260;
      const left = makeWorld(LEFT, 2400, 311, 'cards'), right = makeWorld(RIGHT, 3200, 312, 'article');
      const view: Point[] = [], own: number[] = [];
      for (let i = 0; i < 90; i++) {
        if (i < 20) view.push({ x: ON_RIGHT, y: i * 12 }), own.push(0);
        else if (i < 35) view.push({ x: Math.round(ON_RIGHT - (i - 19) * ON_RIGHT / 15), y: 240 }), own.push(0);
        else if (i < 55) view.push({ x: 0, y: 240 }), own.push((i - 34) * 16);
        else if (i < 70) view.push({ x: Math.round((i - 54) * ON_RIGHT / 15), y: 240 }), own.push(320);
        else view.push({ x: ON_RIGHT, y: 240 - (i - 69) * 12 }), own.push(320);
      }
      const pane = (id: string, origin: number, world: World, base: number): Layer => {
        const viewports: Rect[] = [], path: Point[] = [];
        view.forEach((v, i) => {
          const x0 = Math.max(0, origin - v.x), x1 = Math.min(W, origin + world.width - v.x);
          viewports.push({ x: x0, y: HEADER, width: Math.max(0, x1 - x0), height: H - HEADER });
          path.push({ x: x0 + v.x - origin, y: v.y + (id === 'right' ? own[i] : 0) });
        });
        return { id, viewport: viewports[base], viewports, world, path, ...(id === 'right' ? { parent: 'left' } : {}) };
      };
      return {
        name,
        description: revisit
          ? '同 pane-majority，但右栏与视口一样宽，开头和结尾只看得见右栏，回访看得见它错过的滚动。'
          : '宽的静止左栏占视口多数时，窄右栏自己滚动，之后整个版面二维平移（own_a 的形状）。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [pane('left', 0, left, 45), pane('right', LEFT, right, 10)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 32)],
        frames: frames(view.length),
        expect: expect({ fragments: { left: 0, right: 0 } }),
      };
    }
    case 'pane-rare-scroll': {
      // Two fixed panes like `panes`, but the right one (40% of the body) scrolls in only six frames while the left
      // one scrolls throughout: the nested container docs/ARCHITECTURE.md §十 says the stationary-region rule freezes.
      const left = makeWorld(380, 2400, 321, 'cards'), right = makeWorld(256, 1600, 322, 'article');
      const n = 80, lp: Point[] = [], rp: Point[] = [];
      for (let i = 0; i < n; i++) {
        lp.push({ x: 0, y: i * 6 });
        rp.push({ x: 0, y: 20 * (Math.max(0, Math.min(3, i - 29)) + Math.max(0, Math.min(3, i - 59))) });
      }
      const divider: Overlay = {
        id: 'divider',
        kind: 'fixed',
        draw: (frame) => {
          const r = { x: 380, y: HEADER, width: 4, height: H - HEADER };
          fillRGBA(frame, r, [57, 67, 55]);
          return [r];
        },
      };
      return {
        name,
        description: '两个固定 pane，右边那个只在六帧里自己滚动。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [{ id: 'left', viewport: { x: 0, y: HEADER, width: 380, height: H - HEADER }, world: left, path: lp }, {
          id: 'right',
          viewport: { x: 384, y: HEADER, width: 256, height: H - HEADER },
          world: right,
          path: rp,
        }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 33), divider],
        frames: frames(n),
        expect: expect({ fragments: { left: -1, right: -1 }, limitation: true }),
      };
    }
    case 'gap': {
      const world = makeWorld(1400, 4600, 81, 'cards', 3);
      const path = linearPath([
        { x: 0, y: 0 },
        { x: 0, y: 350 },
        { x: 210, y: 560 },
        { x: 370, y: 240 },
        { x: 140, y: 160 },
        { x: 0, y: 0 },
        { x: 0, y: 350 },
        { x: 280, y: 540 },
      ], [13, 11, 13, 9, 8, 13, 13]);
      path.splice(25, 0, { x: 0, y: 4100 }, { x: 0, y: 4118 });
      return {
        name,
        description: '无重叠跳转后返回：跳转观察保留为独立片段。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 12)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 1 }, diagnostics: { present: ['UNPLACED_FRAGMENT'], absent: ['PROCESSING_ERROR'] } }),
      };
    }
    case 'dynamic': {
      const world = makeWorld(1400, 2200, 91, 'cards', 3);
      const path = linearPath([
        { x: 0, y: 0 },
        { x: 0, y: 350 },
        { x: 210, y: 560 },
        { x: 370, y: 240 },
        { x: 140, y: 160 },
        { x: 0, y: 0 },
        { x: 0, y: 350 },
        { x: 280, y: 540 },
      ], [13, 11, 13, 9, 8, 13, 13]);
      // Split ratchets (world-consistency mask + displacement-spread voting, docs/ARCHITECTURE.md §七).
      // maxContaminatedDynamic covers the animated widget alone (legitimately allowed to keep one moment),
      // measured 10,500px. The overlay side is now at the TARGET: contaminatedOverlay and
      // contaminatedOverlayRecoverable both measure 0, so both ratchets are the default 0 and this scenario
      // asserts the cursor is removed completely rather than merely bounded. Two changes got it there from
      // 442px: verify.ts now attributes an overlay colour only where the overlay actually PAINTED (an
      // overlay rect is a bounding box, and this cursor is a 10px-wide arrow inside a 10×16 one — the widget
      // background showing through the rest of that box was being charged to the cursor), and the
      // world-consistency comparison tolerance now comes from the source (`MediaInfo.noise`), so a lossless
      // scenario is compared EXACTLY instead of against the ±10 levels a decoded recording needs. The
      // cursor's white rows differ from this page's background by a mean |ΔRGB| of 6 and were invisible to
      // every comparison in the pipeline until that changed. maxProvisional is 0: nothing is left unhealed.
      return {
        name,
        description: '页面内动画组件 + 鼠标指针。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path, { dynamics: [animatedWidget({ x: 200, y: 260, width: 150, height: 70 })] })],
        overlays: [
          fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 13),
          cursor((i) => ({ x: 320 + Math.round(Math.sin(i / 5) * 200), y: 240 + Math.round(Math.cos(i / 7) * 150) })),
        ],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          maxContaminatedDynamic: 10801,
          diagnostics: { present: ['TEMPORAL_OR_ALIGNMENT_CONFLICT'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'lazy-load': {
      const world = makeWorld(900, 2000, 101, 'article');
      world.fill({ x: 40, y: 700, width: 500, height: 200 }, [236, 236, 230]);
      world.patch(
        30,
        { x: 40, y: 700, width: 500, height: 200 },
        (scratch) => scratch.picture({ x: 0, y: 0, width: 500, height: 200 }, 4242),
      );
      const path = linearPath([{ x: 0, y: 300 }, { x: 0, y: 900 }, { x: 0, y: 300 }, { x: 0, y: 1000 }], [22, 22, 22]);
      return {
        name,
        description: '懒加载图片在录制中途出现：同一区域存在两个版本。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 14)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          diagnostics: { present: ['TEMPORAL_OR_ALIGNMENT_CONFLICT'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'zoom': {
      const world = makeWorld(1400, 1600, 111, 'cards', 3);
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 500 }, { x: 120, y: 620 }, { x: 120, y: 900 }], [20, 8, 16]);
      const zoom = path.map((_, i) => i < 28 ? 1 : 1.25);
      return {
        name,
        description: '录制中途 pinch zoom：比例变化后的观察成为独立片段，不被缩放混合。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path, { zoom })],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 15)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 1 }, diagnostics: { present: ['SCALE_CHANGE_FRAGMENT'], absent: ['PROCESSING_ERROR'] } }),
      };
    }
    case 'blank': {
      const world = makeWorld(900, 2600, 121, 'article');
      world.fill({ x: 0, y: 700, width: 900, height: 900 }, [251, 250, 246]);
      const path = linearPath([{ x: 0, y: 200 }, { x: 0, y: 1400 }, { x: 0, y: 2000 }], [30, 15]);
      return {
        name,
        description: '大面积纯色：完全空白的帧无法判断运动，只能 best guess 并给出警告。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 16)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 1 },
          diagnostics: { present: ['UNOBSERVABLE_FRAME', 'UNPLACED_FRAGMENT'], absent: ['PROCESSING_ERROR'] },
        }),
      };
    }
    case 'repeated-list': {
      const world = makeWorld(900, 2800, 131, 'list');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1200 }, { x: 0, y: 2300 }], [80, 44]);
      return {
        name,
        description: '高度重复的相同列表行，单向滚动：每步都小于行高的一半或与速度连续，位置可由连续性唯一确定。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 17)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          diagnostics: { present: ['LOW_CONFIDENCE_PLACEMENT'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'springy-glass-thread':
      return floatingThread();
    case 'springy-thread':
      return springyThread();
    case 'spring-thread-flick':
      return springThread('flick');
    case 'spring-thread-drag':
      return springThread('drag');
    case 'spring-thread-flick-moving':
      return springThread('flick', true);
    case 'spring-thread-carry':
      return springThread('carry');
    case 'spring-thread-turn':
      return springThread('turn');
    case 'repeated-list-reversal': {
      const world = makeWorld(900, 2800, 131, 'list');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1500 }, { x: 0, y: 1200 }, { x: 0, y: 2300 }], [100, 20, 44]);
      // maxInvented/maxMismatched ratchet the ambiguous best-guess reconstruction: today's measured invented 563,200 /
      // mismatched 73,026 (its row in the shard reports, test-results/scenarios-{a..d}.json), +~5%.
      return {
        name,
        description:
          '相同列表行中途反向：向上 15px 与向下 29px（行高 44）像素上无法区分，只能 best guess 并明确警告；误差只会是行高的整数倍。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 17)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          maxError: Infinity,
          ambiguousPeriod: 44,
          maxInvented: 591400,
          maxMismatched: 76700,
          diagnostics: { present: ['LOW_CONFIDENCE_PLACEMENT', 'AMBIGUOUS_PATTERN'], absent: ['PROCESSING_ERROR'] },
        }),
      };
    }
    case 'comic': {
      const world = makeWorld(700, 5200, 141, 'comic');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 4700 }], [46]);
      return {
        name,
        description: '长条漫画：大幅图片、快速纵向滚动。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 18)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] } }),
      };
    }
    case 'phone': {
      const PW = 390, PH = 844, TOP = 44, NAV = 64;
      const world = makeWorld(390, 3600, 151, 'cards');
      let path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1400 }, { x: 0, y: 1100 }, { x: 0, y: 2600 }], [30, 8, 26]);
      path = jitter(path, 5, 2, 3);
      const layer: Layer = { id: 'body', viewport: { x: 0, y: TOP, width: PW, height: PH - TOP - NAV }, world, path };
      // Precise overlay-contamination split (docs/ARCHITECTURE.md §七, issue #2; verify.ts's contaminatedOverlayUnobservable
      // / contaminatedOverlayRecoverable): measured 3,192px total overlay contamination (was 4,334px).
      // 1,517px are UNOBSERVABLE — the analytic ceiling for this scenario, computed the same way over every
      // ever-visible main-canvas world pixel regardless of contamination — almost entirely the scrollbar
      // thumb's own interior: this page never scrolls horizontally, and the thumb is drawn on every single
      // frame with no fade, so that ~6-native-px column is never once observed clean. maxContaminatedOverlay-
      // Unobservable is seeded from this exact analytic count.
      //
      // maxContaminatedOverlayRecoverable is DECLARED here (1,759 = measured 1,675 +5%) rather than left at
      // the target 0 — a known limitation with one traced mechanism, not an open question. Every one of the
      // 1,675 is detectable in principle (scrollbar grey #969696 1,223px and FAB #cf6750 452px, both a mean
      // |ΔRGB| ≈ 100 from the true page — nothing here is under a comparison threshold), and 1,240 of them
      // ARE correctly flagged provisional. What is missing is a frame that can HEAL them, and the reason is
      // always the same shape: THE ONLY CLEAN LOOK IS A BOUNDARY FRAME OF THE RECORDING, which the very same
      // pairwise disagreement condemns.
      //   - World (382, 45), frames 0–1: frame 0 is the run's first frame and covers the pixel under the
      //     scrollbar; frame 1 is clean but its only comparable neighbour is frame 0 (frame 2 maps out of
      //     region), so it is condemned too and cannot heal.
      //   - World (335, 3217), frames 63–64: the mirror image at the end. Frame 63 first covers it under the
      //     FAB and is correctly flagged; frame 64 is genuinely clean and is the last frame of the run.
      //   - World (387, 3072), frames 62–64: the thumb is 150px tall against ~58px of scroll per frame, so
      //     the first look (frame 62, prev out of region) has one comparable neighbour — frame 63, also under
      //     the thumb, which AGREES — and only frame 64 is clean, again the last frame.
      // Engine.consistencyMask()'s lone-neighbour excuse exists for exactly this and cannot fire: it needs
      // voting to have independently found the neighbour inconsistent, and voting has no verdict at a
      // recording's boundary — a world position entering at the leading edge with one or two frames left is
      // off screen in every ring partner that clears Dmin, so no comparison is ever possible for it. That is
      // a property of where the recording stops, not of the detector. Only 2 of the 1,675 sit in analysis
      // cells the voting interior mask (`RegionSlot.interior`, rust/long-screen/src/kernels/voting.rs) excludes from voting, so the mask is not what stands in the way.
      // The reveal stage (docs/ARCHITECTURE.md §七) then replaces part of what is left: measured 2,766px total and
      // 1,249px recoverable after it; maxContaminatedOverlay and maxContaminatedOverlayRecoverable are those +5%.
      return {
        name,
        description: '手机竖屏：状态栏、底部导航、悬浮按钮、滚动条、手抖。',
        width: PW,
        height: PH,
        background: [251, 250, 246],
        layers: [layer],
        overlays: [
          fixedBand('status', { x: 0, y: 0, width: PW, height: TOP }, 19, [20, 20, 24]),
          fixedBand('nav', { x: 0, y: PH - NAV, width: PW, height: NAV }, 20, [245, 245, 240]),
          floatingButton({ x: PW - 76, y: PH - NAV - 80, width: 56, height: 56 }),
          scrollbar(() => layer),
        ],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          maxContaminatedOverlay: 2904,
          maxContaminatedOverlayUnobservable: 1517,
          maxContaminatedOverlayRecoverable: 1311,
          maxProvisional: 1304,
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'vfr': {
      const world = makeWorld(900, 2400, 161, 'article');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1500 }], [40]);
      const random = rng(9);
      const list: Scenario['frames'] = [];
      let t = 0;
      for (let i = 0; i < path.length; i++) {
        const d = i === 0 ? .5 : random() < .2 ? .2 : 1 / 60 + random() * .02;
        list.push({ time: t, duration: d });
        t += d;
      }
      for (const k of [10, 11, 25]) {
        path[k] = path[k - 1];
      }
      return {
        name,
        description: '可变帧率、超长首帧、重复帧。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 21)],
        frames: list,
        expect: expect({
          fragments: { body: 0 },
          diagnostics: { present: ['TEMPORAL_UNDERSAMPLING'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'retina': {
      const RW = 1280, RH = 896, RH_HEADER = 96;
      const world = makeWorld(2000, 2600, 171, 'cards', 3);
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 700 }, { x: 300, y: 1100 }, { x: 500, y: 400 }, { x: 0, y: 0 }], [
        14,
        10,
        12,
        12,
      ]);
      return {
        name,
        description: '2× 高分辨率录屏：分析在 1/2 尺度进行，输出保持原像素。',
        width: RW,
        height: RH,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: RH_HEADER, width: RW, height: RH - RH_HEADER }, world, path }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: RW, height: RH_HEADER }, 22)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          factor: 2,
          diagnostics: { present: ['ANALYSIS_PYRAMID'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'factor4': {
      // A height not divisible by 4 (to exercise downscaleGray's truncating floor(), not just the exact case) was tried
      // here and made the scenario fail (165px placement error) — reverted; geometry stays exact per-axis, only the
      // factor claim is fixed (see analysisSize: 480 at the call site and `factor: 4` below).
      const RW = 1920, RH = 1080, RH_HEADER = 80;
      const world = makeWorld(2400, 2600, 181, 'cards', 4);
      const path = linearPath([{ x: 0, y: 0 }, { x: 200, y: 900 }, { x: 400, y: 300 }], [14, 12]);
      // No overlay or dynamic here; at this scenario's factor (4, the largest any scenario uses),
      // solve()'s displacement-spread consistency voting (docs/ARCHITECTURE.md §七) would leave a small,
      // scattered residual of unhealed flags even with the local-search radius scaled to the analysis factor
      // and the strictest (6/6 unanimous) finalisation threshold — root-caused to genuine downscaleGray
      // box-filter PHASE noise: the box-filter grid is fixed to SCREEN pixel 0,0 in every frame, not to world
      // content, so the same world pixel lands in analysis cells at a different sub-cell phase in frame T vs
      // a ring partner S whenever their pose delta isn't a multiple of the factor (true for nearly every
      // partner pair), which flips a small fraction of individual comparisons on fine "cards" edges/borders
      // even after the local search. A region-masked, edge-replicated 3×3 box-blur of the analysis luma
      // (computeBoxGray in solve(), gated off at f=1 where no such phase exists) suppresses this at the
      // comparison level rather than requiring near-unanimity to statistically drown it out, which is what
      // let the finalisation rule move from literal 6/6 unanimity to the ratio rule below it without
      // reopening this residual — now genuinely 0, so no ratchet here (default 0, exact).
      return {
        name,
        description: '桌面横屏 1080p；以 analysisSize 480 运行时分析因子为 4（默认 640 下为 3）。',
        width: RW,
        height: RH,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: RH_HEADER, width: RW, height: RH - RH_HEADER }, world, path }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: RW, height: RH_HEADER }, 23)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          factor: 4,
          diagnostics: { present: ['ANALYSIS_PYRAMID'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
        // Must run at analysisSize 480 to hit factor 4 (the default 640 gives factor 3); see the description above.
        settings: { analysisSize: 480 },
      };
    }
    case 'geometry-change': {
      const world = makeWorld(900, 2000, 191, 'article');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 900 }], [40]);
      const list = frames(path.length).map((f, i) => i >= 20 ? { ...f, width: H, height: W } : f);
      return {
        name,
        description: '录制中途方向/尺寸改变：保留前缀，明确报告。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 24)],
        frames: list,
        expect: expect({
          fragments: { body: 0 },
          status: 'partial',
          frames: 20,
          diagnostics: { present: ['DECODE_PREFIX_ONLY'], absent: ['NONFINITE_POSE'] },
        }),
      };
    }
    case 'inset-glass-footer':
      return insetGlassFooter(linearPath([{ x: 0, y: 0 }, { x: 0, y: 1248 }, { x: 0, y: 936 }, { x: 0, y: 936 }], [64, 16, 18]), 30);
    case 'settled-glass-thread':
      return settledGlassThread();
    case 'rested-hover-bubble':
      return restedHoverBubble(W, H, HEADER);
    case 'rested-hover-bubble-leaves':
      return restedHoverBubble(W, H, HEADER, -3, name, true);
    case 'rested-hover-bubble-early':
      return restedHoverBubble(W, H, HEADER, -3, name);
    case 'rested-pointer-nudge':
      return restedHoverBubble(W, H, HEADER, 8, name, false, true);
    case 'bounced-glass-footer':
      return bouncedGlassFooter(30);
    case 'narrow-glass-capsule':
      return narrowGlassCapsule(linearPath([{ x: 0, y: 0 }, { x: 0, y: 1248 }, { x: 0, y: 936 }, { x: 0, y: 936 }], [64, 16, 18]), 30);
    case 'margin-under-bar':
    case 'pan-under-bar': {
      // Failure cases for the top-band collapse (review f1): nothing moves above where the page starts, so a blank page
      // margin under a bar that never changes (64 px), or the page's own blank top rows, while the view pans along the
      // top, look like a taller bar that collapses once the page scrolls. The page's top rows were then given to the
      // bar, off the print, which only the truth count sees.
      const margin = name === 'margin-under-bar', world = makeWorld(900, 2400, 201, 'article');
      if (margin) world.fill({ x: 0, y: 0, width: 900, height: 64 }, [236, 240, 244]);
      const path = linearPath([{ x: 0, y: 0 }, { x: 180, y: 0 }, { x: 180, y: 1400 }], [30, 50]);
      return {
        name,
        description: margin
          ? '固定的顶栏下面，页面顶端有一条 64 px 的纯色留白；先横着平移，再往下滚。'
          : '固定的顶栏下面紧接着页面；先沿页顶横着平移，再往下滚。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 25)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 } }),
      };
    }
    case 'toolbar-collapse':
    case 'light-toolbar-collapse': {
      const world = makeWorld(900, 2400, 201, 'article');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1400 }], [50]);
      // `light-toolbar-collapse`: the bar in the page's own paper colour with dark text, so its lower half is blank
      // rows that neither stay put nor move to the learner (a failure case for the band-edge condition in
      // band_collapse: the lowest row that stays put is the bar's text, about 40 rows above its edge, unless page text
      // passes right under the edge).
      const light = name === 'light-toolbar-collapse', paper: RGB = [251, 250, 246], ink: RGB = [40, 44, 52];
      const tall = light
          ? fixedBand('header', { x: 0, y: 0, width: W, height: 96 }, 25, paper, ink)
          : fixedBand('header', { x: 0, y: 0, width: W, height: 96 }, 25),
        short = light
          ? fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 25, paper, ink)
          : fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 25);
      const viewports = path.map((_, index) => {
        const y = index < 30 ? 96 : HEADER;
        return { x: 0, y, width: W, height: H - y };
      });
      const layer: Layer = {
        id: 'body',
        viewport: viewports[0],
        viewports,
        world,
        path: path.map((p, index) => ({ x: p.x, y: p.y + viewports[index].y - viewports[0].y })),
      };
      const header: Overlay = {
        id: 'header',
        kind: 'dynamic',
        draw: (frame, index, time) => index < 30 ? tall.draw(frame, index, time) : short.draw(frame, index, time),
      };
      // Issue #1. The learner finds the bar's collapse (rust/long-screen/src/kernels/regions/epochs.rs::band_collapse:
      // 96 → 48 rows at frame 30) and gives the bar and the page ownership epochs, so every check is exact. Before
      // epochs the page region kept the bar's rows 18–96 and the first frame wrote the tall bar's lower part into the
      // page canvas: invented 48,360 px (620 × 78), checked only against a 10% limit.
      return {
        name,
        description: light
          ? '浅色地址栏收起：栏与页面同色，栏下半截是空白；正文可视区在录制中途变大。'
          : '地址栏收起：正文可视区在录制中途变大，栏与页面按时期交接这条带。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [layer],
        overlays: [header],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, framedBands: [{ edge: 'top', height: 96, frame: 0 }] }),
      };
    }
    case 'toolbar-returns': {
      // The bar of toolbar-collapse comes back: 96 rows for 30 frames, 48 while the page scrolls down to row 1100, 96
      // again from frame 90 as the page scrolls back up (Safari shows its bar again on a scroll up). The learner finds
      // the one collapse and gives the page a rect from row 18 with the bar's rows excluded in each epoch. Drift
      // control compared anchor patches that had scrolled up under the bar, inside the rect but not the page, and put
      // the page 1 px off from frame 52 on although odometry was exact: 157,929 mismatched pixels, not caused by the
      // bar's return (rust/long-screen/src/kernels/track/reacquire.rs::patches_clear_of).
      const world = makeWorld(900, 2400, 201, 'article');
      const raw = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1100 }, { x: 0, y: 700 }], [90, 19]);
      const tallAt = (i: number) => i < 30 || i >= 90;
      const viewports = raw.map((_, i) => {
        const y = tallAt(i) ? 96 : HEADER;
        return { x: 0, y, width: W, height: H - y };
      });
      const layer: Layer = {
        id: 'body',
        viewport: viewports[0],
        viewports,
        world,
        path: raw.map((p, i) => ({ x: p.x, y: p.y + viewports[i].y - viewports[0].y })),
      };
      const tall = fixedBand('header', { x: 0, y: 0, width: W, height: 96 }, 25),
        short = fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 25);
      const header: Overlay = {
        id: 'header',
        kind: 'dynamic',
        draw: (frame, index, time) => tallAt(index) ? tall.draw(frame, index, time) : short.draw(frame, index, time),
      };
      return {
        name,
        description: '地址栏收起又展开：往下滚时栏收起，往回滚时栏重新展开。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [layer],
        overlays: [header],
        frames: frames(raw.length),
        expect: expect({ fragments: { body: 0 } }),
      };
    }
    case 'chrome-everything': {
      const world = makeWorld(900, 2600, 211, 'article');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1200 }, { x: 0, y: 900 }, { x: 0, y: 1900 }], [24, 8, 20]);
      // Split ratchets (world-consistency mask + displacement-spread voting, docs/ARCHITECTURE.md §七).
      // maxContaminatedDynamic covers the caret/counter/video trio alone (legitimately allowed to keep one
      // moment): measured 57,579px; the ratchet keeps its earlier, higher value rather than being re-seeded up.
      // Precise overlay split (docs/ARCHITECTURE.md §七, issue #2): measured 3,569px total overlay contamination, down
      // from 9,534px. 1,664px are UNOBSERVABLE — the analytic ceiling, computed the same way over every
      // ever-visible main-canvas world pixel regardless of contamination — the FAB's own trailing-corner
      // content that never migrates toward any future frame's leading edge before the fixed-length recording
      // ends (its 52×52 footprint sits at the viewport's OWN bottom-right corner, the freshest-revealed
      // content in most frames it touches). maxContaminatedOverlayUnobservable is seeded from that count.
      //
      // maxContaminatedOverlayRecoverable is DECLARED here (2,001 = measured 1,905 +5%) rather than left at
      // the target 0 — a known limitation with one traced mechanism. It was 7,870 before this pass; ~2,880 of
      // that was the FAB's white [255,255,255] glyph over this page's [251,250,246] background, a mean
      // |ΔRGB| of 6 that no comparison could see until the world-consistency tolerance started coming from
      // the source (`MediaInfo.noise`: 0 for a lossless scenario, the H.264/VP9 headroom for a real
      // recording). What is left is the same recording-boundary shape traced pixel by pixel on `phone`:
      // 1,615 of the 1,905 ARE flagged provisional and simply never meet a frame allowed to heal them.
      // World (603, 2209) is the type case — frame 51 first covers it under the FAB and is correctly
      // flagged, frame 52 is genuinely clean and is the LAST frame of the run, and the same pairwise
      // disagreement condemns frame 52 as well, with voting silent for both (a world position entering at
      // the leading edge one frame before the end is off screen in every ring partner that clears Dmin).
      // NONE of the 1,905 sit in analysis cells the voting interior mask (`RegionSlot.interior`, rust/long-screen/src/kernels/voting.rs) excludes from voting.
      // maxProvisional bounds the provisional bits left in the final tiles: 2,080 (the render pass alone ends with
      // 32,151 net flags; the reveal stage replaces most of them).
      // The reveal stage (docs/ARCHITECTURE.md §七) then replaces most of the recoverable residue: measured 1,966px total
      // and 302px recoverable after it; maxContaminatedOverlay and maxContaminatedOverlayRecoverable are those +5%.
      return {
        name,
        description: '固定栏、悬浮按钮、toast、闪烁光标、实时计数器、播放中的视频同时存在。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [
          body(world, path, {
            dynamics: [
              blinkingCaret({ x: 60, y: 130, width: 2, height: 14 }),
              liveCounter({ x: 700, y: 400, width: 120, height: 28 }),
              playingVideo({ x: 100, y: 1500, width: 320, height: 180 }, 77),
            ],
          }),
        ],
        overlays: [
          fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 26),
          floatingButton({ x: W - 72, y: H - 72, width: 52, height: 52 }),
          toast({ x: 160, y: H - 90, width: 320, height: 40 }, 18, 34),
          cursor((i) => ({ x: 400 + Math.round(Math.sin(i / 4) * 120), y: 300 + Math.round(Math.cos(i / 6) * 90) })),
        ],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          maxContaminatedOverlay: 2064,
          maxContaminatedOverlayUnobservable: 1664,
          maxContaminatedOverlayRecoverable: 317,
          maxContaminatedDynamic: 60436,
          maxProvisional: 2080,
          diagnostics: { present: ['TEMPORAL_OR_ALIGNMENT_CONFLICT'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'glimpse': {
      const world = makeWorld(900, 3000, 221, 'cards');
      const path: Point[] = [];
      for (let i = 0; i < 12; i++) {
        path.push({ x: 0, y: i * 20 });
      }
      // One frame in the middle of a fast sweep exposes content seen in no other frame.
      path.push(
        { x: 0, y: 520 },
        { x: 0, y: 820 },
        { x: 0, y: 1100 },
        { x: 0, y: 1360 },
        { x: 0, y: 1600 },
        { x: 0, y: 1820 },
        { x: 0, y: 2020 },
        { x: 0, y: 2180 },
        { x: 0, y: 2300 },
      );
      for (let i = 0; i < 10; i++) {
        path.push({ x: 0, y: 2300 + i * 15 });
      }
      return {
        name,
        description: '快速扫过：某些内容仅在一帧可见，仍必须进入结果。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 27)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] } }),
      };
    }
    case 'menu-bar': {
      // A screen-fixed bar shows one toolbar until frame 24, cross-fades over eight frames to another and keeps it (a
      // menu bar that appears during a recording). A mouse pointer sweeps across it 27 px a frame in frames 0–3 (so
      // frame 0 shows it) and again in frames 20–34, through the whole fade and past it. The bar's canvas must show the
      // settled toolbar without the pointer: no pointer trail, no frame of the fade, nothing of the first toolbar.
      // The recording is long and the pointer is in the bar for few of its frames: region learning reads a row's mean
      // change over the whole recording, and in a 90-frame version the pointer's rows changed often enough that only
      // the bar's top 17–24 rows were learned as fixed.
      const world = makeWorld(900, 2400, 231, 'article');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1900 }], [299]);
      const n = path.length, bar = { x: 0, y: 0, width: W, height: HEADER };
      const before = fixedBand('header', bar, 29, [24, 26, 30]), after = fixedBand('header', bar, 28);
      const pointer = cursor((i) => ({ x: 30 + (i * 27) % 560, y: 14 }));
      return {
        name,
        description: '固定栏中途淡出换成另一条栏，鼠标指针在栏里扫过：栏的画布只留下最后的样子，不留指针。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [
          {
            id: 'header',
            kind: 'fixed',
            settled: n - 1,
            draw: (frame, index, time) => {
              const alpha = Math.min(1, Math.max(0, (index - 23) / 8));
              const start = (bar.y * frame.width) * 4, end = ((bar.y + bar.height) * frame.width) * 4;
              before.draw(frame, index, time);
              const old = frame.data.slice(start, end), rects = after.draw(frame, index, time);
              for (let i = start; i < end; i++) {
                frame.data[i] = Math.round(old[i - start] * (1 - alpha) + frame.data[i] * alpha);
              }
              return rects;
            },
          },
          {
            id: 'cursor',
            kind: 'dynamic',
            draw: (frame, index, time) => index < 4 || (index >= 20 && index < 35) ? pointer.draw(frame, index, time) : [],
          },
        ],
        frames: frames(n),
        expect: expect({
          fragments: { body: 0 },
          diagnostics: { present: ['TEMPORAL_OR_ALIGNMENT_CONFLICT'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'live-bar': {
      // A screen-fixed bar whose status light changes colour every third frame for the whole recording, as content
      // scrolling under a translucent header does (test_8): the bar settles into a new state in a third of its frames,
      // so it is not one bar with a few states. Its canvas keeps frame 0 as it was (the light's first colour), and the
      // framed print keeps the reference frame. The light stays in place: a mark moving along the bar every third frame
      // pulled the body's placement off by 1 px.
      const world = makeWorld(900, 2400, 231, 'article');
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1900 }], [299]);
      const bar = { x: 0, y: 0, width: W, height: HEADER }, light = { x: 300, y: 18, width: 16, height: 12 };
      const band = fixedBand('header', bar, 251);
      const colours: RGB[] = [[214, 136, 112], [120, 160, 140], [203, 211, 197], [90, 110, 180], [240, 200, 90]];
      return {
        name,
        description: '固定栏里的内容一直在变（像内容在半透明标题栏下滚过）：栏的画布保留第 0 帧，不取最后的样子。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [
          {
            id: 'header',
            kind: 'fixed',
            settled: 0,
            draw: (frame, index, time) => {
              const rects = band.draw(frame, index, time), k = Math.floor(index / 3);
              fillRGBA(frame, light, colours[k % colours.length]);
              return rects;
            },
          },
        ],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'overscroll': {
      // Elastic overscroll at every edge of a 900×1800 page: the viewport runs past the page's edge and shows the
      // scenario background there (the browser's overscroll gap), which is not page content. A fling into the bottom
      // edge overshoots and decays back exponentially; a pan into the right edge does the same; a drag past the top
      // edge is held for a while before release; a pan past the left edge springs back only part of the way before
      // the user pans away (the left edge itself is where the page rested earlier). The page ends with an ordinary
      // reversal inside it, which must not be mistaken for a bounce.
      const world = makeWorld(900, 1800, 241, 'article');
      const path: Point[] = [];
      const run = (xs: number[], ys: number[]) => xs.forEach((x, i) => path.push({ x, y: ys[i] }));
      const ys = (values: number[], x: number) => run(values.map(() => x), values);
      const xs = (values: number[], y: number) => run(values, values.map(() => y));
      ys([0, 0, 0, 0, 60, 150, 270, 420, 590, 760, 920, 1060, 1180, 1280, 1350, 1400], 0);
      // Bottom edge at 1400: overshoot to 1448, exponential decay, settle.
      ys([1430, 1445, 1448, 1444, 1437, 1429, 1422, 1416, 1411, 1407, 1404, 1402, 1401, 1400, 1400, 1400, 1400], 0);
      // Right edge at 260: overshoot to 290, decay, settle.
      xs([30, 70, 120, 170, 215, 250, 260, 275, 286, 290, 287, 281, 275, 270, 266, 263, 261, 260, 260, 260, 260], 1400);
      // Top edge at 0: a drag past it, held at -40, released.
      ys([1300, 1150, 980, 800, 620, 450, 300, 170, 70, 10, 0, -12, -22, -30, -36, -40, -40, -40, -40, -40], 260);
      ys([-27, -17, -10, -6, -3, -1, 0, 0, 0, 0], 260);
      // Left edge at 0: past it to -26, part of the way back, then away before settling.
      xs([200, 140, 80, 30, 0, -14, -22, -26, -24, -19, -14, -10, -7, -5, -5, 8, 40, 90, 140], 0);
      // An ordinary reversal inside the page.
      ys([60, 180, 330, 480, 600, 680, 720, 700, 640, 560, 500, 470, 460, 460, 500, 600, 720], 140);
      return {
        name,
        description: '弹性越界：滚过页面边缘时露出的底色不是页面内容。',
        width: W,
        height: H,
        background: [226, 229, 234],
        layers: [body(world, path, { pageEdges: true })],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 241)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          bounds: { x: 0, y: HEADER, width: 900, height: 1800 },
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'edge-arc-turn': {
      // The demo recording's path (static/demo/sample.mp4) on a page with plain margins: it starts still at the
      // page's top-left, pans right along the top bowed 30 and then 20 px down, runs down the right side bowed 36 and
      // 24 px in, holds in the bottom-right corner and heads back. Each bow eases into its turn like a spring and holds
      // its far point for a few frames while the other axis keeps moving, 20 px inside the top and 23 px inside the
      // right side; read as springs, those turns became page edges and the plain margin past them, one colour like an
      // overscroll band, was left out of the print. No frame runs past the page.
      const world = makeWorld(1500, 1100, 251, 'cards', 2);
      world.fill({ x: 1500 - 48, y: 0, width: 48, height: 1100 }, [251, 250, 246]);
      const ease = {
        in: (t: number) => t * t,
        out: (t: number) => 1 - (1 - t) * (1 - t),
        inOut: (t: number) => (1 - Math.cos(Math.PI * t)) / 2,
      };
      const path: Point[] = [];
      let at = { x: 0, y: 0 };
      const hold = (n: number) => {
        for (let i = 0; i < n; i++) path.push({ x: Math.round(at.x), y: Math.round(at.y) });
      };
      const move = (to: Point, n: number, e: (t: number) => number, bow: number) => {
        const length = Math.hypot(to.x - at.x, to.y - at.y) || 1;
        const normal = { x: -(to.y - at.y) / length, y: (to.x - at.x) / length };
        for (let i = 1; i <= n; i++) {
          const t = i / n, s = e(t), bend = bow * Math.sin(Math.PI * t);
          path.push({
            x: Math.round(at.x + (to.x - at.x) * s + normal.x * bend),
            y: Math.round(at.y + (to.y - at.y) * s + normal.y * bend),
          });
        }
        at = to;
      };
      hold(9);
      move({ x: 430, y: 0 }, 28, ease.in, 30);
      move({ x: 860, y: 0 }, 28, ease.out, 20);
      move({ x: 860, y: 350 }, 28, ease.inOut, 36);
      move({ x: 860, y: 700 }, 28, ease.inOut, 24);
      hold(12);
      move({ x: 300, y: 400 }, 30, ease.inOut, 0);
      return {
        name,
        description: '沿页缘弯着平移：在录到范围的最外端折返、像回弹一样缓停，但页面在别处才停稳，折返处不是页面的边。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [body(world, path)],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 251)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          bounds: { x: 0, y: HEADER, width: 1500, height: 1100 },
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'overscroll-sideways': {
      // A real spring while the page pans sideways (test_1, test_4): the page is flung down into its bottom edge while
      // the hand already scrolls right 40 px a frame, runs 40 px past the edge, springs back while still panning, comes
      // to rest at the edge and later scrolls away. The overscroll background past the edge is not page content, so
      // the print must end at the page's bottom edge.
      const world = makeWorld(2000, 1400, 253, 'cards', 3);
      const path: Point[] = [];
      for (let i = 0; i < 5; i++) path.push({ x: 0, y: 600 });
      for (const y of [660, 730, 800, 860, 910, 950, 980, 1000, 1020, 1034, 1040, 1037, 1031, 1024, 1018, 1013, 1009]) {
        path.push({ x: path[path.length - 1].x + (y > 1000 || path.length > 18 ? 40 : 0), y });
      }
      for (const y of [1006, 1004, 1003, 1002, 1001, 1000, 1000, 1000]) path.push({ x: path[path.length - 1].x + 40, y });
      const rest = path[path.length - 1];
      for (let i = 0; i < 10; i++) path.push({ ...rest });
      for (const y of [960, 880, 780, 680, 600]) path.push({ x: rest.x, y });
      return {
        name,
        description: '横向平移中的回弹：页面越过底边再弹回，弹回时仍在横向平移，越界露出的底色不是页面内容。',
        width: W,
        height: H,
        background: [226, 229, 234],
        layers: [body(world, path, { pageEdges: true })],
        overlays: [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 253)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          // The first frame's pose (0, 600) is the canvas origin: the page from row 600 to its bottom edge (row 1400),
          // and the 680 px the path pans right plus one viewport across.
          bounds: { x: 0, y: HEADER, width: 680 + W, height: 800 },
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
      };
    }
    case 'scroll-back-cards': {
      // 1080p cards at factor 4 (`factor4`'s page and settings), down diagonally to x = 400 and back up. Moving back
      // up, each frame shows new text in the region's top rows where the previous frame showed blank card; those
      // rows' page partners lie above the region, so only standing still can explain them, and the white pixels beside
      // the glyph edges matched the previous frame's white exactly. Frames 29 and 34 got a sticky band down to the next
      // card border, and the 776 pixels of text only they showed were missing from the print.
      const RW = 1920, RH = 1080, RH_HEADER = 80;
      const world = makeWorld(2400, 2600, 181, 'cards', 4);
      const path = linearPath([{ x: 0, y: 0 }, { x: 200, y: 900 }, { x: 400, y: 1500 }, { x: 300, y: 700 }], [14, 12, 12]);
      return {
        name,
        description: '1080p 卡片页、分析因子 4：斜向往下再往回滚，顶端新出现的文字不是吸顶栏。',
        width: RW,
        height: RH,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: RH_HEADER, width: RW, height: RH - RH_HEADER }, world, path }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: RW, height: RH_HEADER }, 823)],
        frames: frames(path.length),
        expect: expect({
          fragments: { body: 0 },
          factor: 4,
          diagnostics: { present: ['ANALYSIS_PYRAMID'], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR'] },
        }),
        settings: { analysisSize: 480 },
      };
    }
    case 'large-title-collapse':
    case 'large-title-buttons': {
      // An iOS large-title navigation bar (new_ip_1): in the first frames of the scroll the large title rides up with the
      // content and is clipped away while the small centred title fades in, and the bar loses 44 px, the content under it
      // gaining those rows; from then on the bar stays
      // pinned for the rest of the recording. The bar's pixels move inside it during the collapse, so it is not one
      // static band from frame 0, and the rows it gives up become page rows. Ideal: the status bar and the collapsed
      // bar are fixed canvases, the page is one canvas.
      const PW = 390, PH = 844, TOP = 44, TALL = 96, SHORT = 52, COLLAPSE = 8, n = 140;
      const buttons = name === 'large-title-buttons';
      const world = makeWorld(PW, 4400, 261, 'cards');
      const progress = (i: number) => Math.min(1, i / COLLAPSE), barHeight = (i: number) => Math.round(TALL - (TALL - SHORT) * progress(i));
      const scroll: number[] = [];
      for (let i = 0, y = 200; i < n; i++) {
        scroll.push(y);
        y += Math.min(26, 4 + i * 2);
      }
      const viewports = scroll.map((_, i) => {
        const top = TOP + barHeight(i);
        return { x: 0, y: top, width: PW, height: PH - top };
      });
      const layer: Layer = {
        id: 'body',
        viewport: viewports[0],
        viewports,
        world,
        path: scroll.map((s, i) => ({ x: 0, y: s + viewports[i].y - viewports[0].y })),
      };
      const ink: RGB = [28, 28, 30], paper: RGB = [247, 247, 245];
      const mix = (a: RGB, b: RGB, t: number) => a.map((v, c) => Math.round(v * (1 - t) + b[c] * t)) as RGB;
      const header: Overlay = {
        id: 'header',
        kind: 'fixed',
        settled: n - 1,
        draw: (frame, index) => {
          const t = progress(index), h = barHeight(index), band = new World(PW, h, paper);
          if (buttons) {
            // The buttons stay put from the first frame (new_ip_1: "Edit" on a glass capsule at the left, a filter
            // icon on a glass circle at the right); only the title changes while the bar collapses.
            band.fill({ x: 12, y: 8, width: 60, height: 36 }, [232, 232, 236]);
            band.textLine(22, 16, 40, 2613, [10, 132, 255], 1.1);
            band.fill({ x: PW - 48, y: 8, width: 36, height: 36 }, [232, 232, 236]);
            lineIcon(band, { x: PW - 40, y: 16, width: 20, height: 20 }, 2614, ink);
          } else {
            band.fill({ x: 12, y: 14, width: 14, height: 22 }, [10, 132, 255]);
          }
          if (t > 0) band.textLine(150, 16, 90, 2611, mix(paper, ink, t));
          // The large title rides up with the content until the shrinking bar clips it away.
          if (t < 1) band.textLine(16, TALL - 44 - (scroll[index] - scroll[0]), 210, 2612, ink, 2.2);
          band.fill({ x: 0, y: h - 1, width: PW, height: 1 }, [198, 198, 200]);
          frame.data.set(band.data, TOP * frame.width * 4);
          return [{ x: 0, y: TOP, width: PW, height: h }];
        },
      };
      return {
        name,
        description: buttons
          ? 'iOS 大标题导航栏，左右各一个从第一帧起就不动的按钮：开始滚动的几帧里大标题缩成小标题、栏变矮，之后一直钉在屏幕上。'
          : 'iOS 大标题导航栏：开始滚动的几帧里大标题缩成小标题、栏变矮，之后一直钉在屏幕上。',
        width: PW,
        height: PH,
        background: [251, 250, 246],
        layers: [layer],
        overlays: [fixedBand('status', { x: 0, y: 0, width: PW, height: TOP }, 262, [20, 20, 24]), header],
        frames: frames(n),
        expect: buttons
          // Regions as first measured: the status bar is the change test's top band (0–48) and the collapsed bar a
          // region of its own (48–96), fixed because its cells hardly move (`regions/construct.rs`, activity under 8 %
          // of the page's), so the print starts under the bar. On new_ip_1 the bar moved enough to stay a moving region
          // until the stationary-region rule froze it; this opaque bar does not (nor with the page showing through it
          // at up to 50 %, tried), so the scenario guards the split of a still bar from the page, not that rule. Still
          // a limitation: the rows the bar gives up while it collapses (96–140, frames 0–7) belong to the page region
          // for the whole run, so the tall bar's lower part and the large title riding up through it reach the page
          // canvas: invented 16,770, mismatched 2,592. The collapse epoch (`epochs.rs::band_collapse`,
          // toolbar-collapse) does not apply: it stretches a full-width top band and needs 8 frames before the split,
          // and here the bar is a frozen region and shrinks over the first 8 frames. Ratchets are those +5 %. Ideal:
          // all 0.
          ? expect({
            fragments: { body: 0 },
            limitation: true,
            maxInvented: 17600,
            maxMismatched: 2720,
            diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
          })
          // Without the buttons the bar has no standing-still structure. Measured on main (c65e33e): the collapsing bar
          // is learned as part of the page region (fixed region only the 48 px status bar), so the bar's frames land on
          // top of the print: invented 35,490, mismatched 1,214, provisional 610 in the render pass; ratchets are those
          // +5 %, except maxProvisional, which bounds the provisional bits left in the final tiles (510). Ideal: all 0,
          // and the status bar plus the collapsed bar fixed. The button variant is a scenario of its own so that these
          // ratchets keep guarding this case.
          : expect({
            fragments: { body: -1 },
            limitation: true,
            maxInvented: 37300,
            maxMismatched: 1280,
            maxProvisional: 510,
            diagnostics: { present: [], absent: ['PROCESSING_ERROR', 'NONFINITE_POSE'] },
          }),
      };
    }
    case 'header-lag-collapse': {
      // A phone feed whose header collapses late and at its own speed (new_ip_8, Bilibili): under a pinned status bar a
      // search row and a tab row sit over the page. The page starts scrolling first while the header stays put for two
      // frames, then the header slides up 2 → 12 px a frame, far slower than the page, until the search row is gone under
      // the status bar and the tab row stays pinned; later the page scrolls back and the header slides down again at its
      // own speed. Right under the expanded header the page has a carousel that changes every frame. Ideal: nothing of
      // the header on the page canvas, and the carousel as of one clean moment.
      const PW = 390, PH = 844, TOP = 48, SEARCH = 52, TABS = 40, HEADER = SEARCH + TABS;
      const world = makeWorld(PW, 4200, 301, 'cards');
      const carousel = { x: 12, y: HEADER - 8, width: PW - 24, height: 260 };
      world.fill({ x: 0, y: 0, width: PW, height: carousel.y + carousel.height + 16 }, [251, 250, 246]);
      world.paragraph(16, 12, PW - 32, 3, 3011);
      // Per-frame header steps (screen px, upward) and page steps: six still frames with the carousel playing; the page
      // moving on frames 6 and 7 with the header still; then both moving, the header at under a fifth of the page's
      // speed, until it is collapsed; a long scroll with the tab row pinned; a scroll back up while the header expands
      // again at its own speed (so the pinned rows are not a fixed band, as on the real page); and still frames.
      const slide = [2, 3, 4, 5, 6, 8, 10, 12, 2], fast = [24, 28, 32, 36, 40, 44, 48, 52, 52];
      const headerSteps = [...Array(8).fill(0), ...slide, ...Array(33).fill(0), ...slide.map((v) => -v), ...Array(8).fill(0)];
      const pageSteps = [
        ...Array(6).fill(0),
        20,
        22,
        ...fast,
        ...Array(33).fill(40),
        ...fast.toReversed().map((v) => -v),
        ...Array(8).fill(0),
      ];
      const n = headerSteps.length, lift: number[] = [], scroll: number[] = [];
      for (let i = 0, u = 0, y = 0; i < n; i++) {
        u += headerSteps[i];
        y += pageSteps[i];
        lift.push(u);
        scroll.push(y);
      }
      const paper: RGB = [247, 247, 245], band = new World(PW, HEADER, paper);
      // Avatar, search field and icon; tab labels as dense glyph strips (pictures), whose rows all differ from the rows a
      // couple of pixels away, as anti-aliased text does: the header moving 2 px is no longer a zero-motion band.
      band.picture({ x: 12, y: 10, width: 32, height: 32 }, 3012);
      band.fill({ x: 54, y: 10, width: PW - 112, height: 32 }, [232, 232, 236]);
      band.textLine(70, 20, 150, 3013, [120, 120, 126]);
      band.picture({ x: PW - 46, y: 12, width: 28, height: 28 }, 3014);
      for (let k = 0; k < 5; k++) band.picture({ x: 16 + k * 74, y: SEARCH + 10, width: 48, height: 18 }, 3015 + k);
      band.fill({ x: 16 + 74, y: SEARCH + TABS - 5, width: 48, height: 3 }, [251, 114, 153]);
      band.fill({ x: 0, y: HEADER - 1, width: PW, height: 1 }, [198, 198, 200]);
      const header: Overlay = {
        id: 'header',
        kind: 'dynamic',
        draw: (frame, index) => {
          const top = TOP - lift[index], from = Math.max(TOP, top);
          for (let y = from; y < top + HEADER; y++) {
            frame.data.set(band.data.subarray((y - top) * PW * 4, (y - top + 1) * PW * 4), y * frame.width * 4);
          }
          return [{ x: 0, y: from, width: PW, height: top + HEADER - from }];
        },
      };
      return {
        name,
        description: '手机信息流：页面先滚，顶栏晚两帧才以自己的小速度往上收，之后标签栏钉在状态栏下；顶栏下面是每帧都在换的轮播图。',
        width: PW,
        height: PH,
        background: [251, 250, 246],
        layers: [{
          id: 'body',
          viewport: { x: 0, y: TOP, width: PW, height: PH - TOP },
          world,
          path: scroll.map((y) => ({ x: 0, y })),
          dynamics: [playingVideo(carousel, 3020)],
        }],
        overlays: [header, fixedBand('status', { x: 0, y: 0, width: PW, height: TOP }, 302, [20, 20, 24])],
        frames: frames(n),
        // Measured before sticky bands could slide: no STICKY_OCCLUSION while the header is in motion (frames 8–16 and 50–57), nor on frames 6–7
        // where it is still over a scrolling page, so its rows reach the compositor; 56 px of it stay on the page canvas
        // over rows seen clean (recoverable). The other 17,336 px of contaminatedOverlay are the 44 rows under the tab row
        // at pose 0, never seen without the header (unobservable; the analytic ceiling, 91,824, also counts the carousel,
        // a page-space dynamic that is never "clean"). The carousel keeps frame 5, the last still frame, so new_ip_8's
        // duplicated tab row (its carousel took a frame with the header over it) does not reproduce here; and unlike
        // new_ip_8 the pinned tab row is learned as a fixed band (screen 48–96). contaminatedDynamic is the carousel
        // keeping one moment. Ratchets are the measured values +5 % (the analytic ceiling exactly).
        // Since sticky_occlusions accepts a band moving at a small speed of its own, frames 12–16 and 54, 55, 57 and 58
        // get their band. Frames 6–11 still do not, although the kernel finds the band there with the true page step
        // (on new_ip_8 the same gap is the pose coming through the anchor, which hands sticky_occlusions a zero step);
        // nor do 50–53 and 56, whose header rows have their page partner in the status bar. Measured contaminatedOverlay
        // 17,304, recoverable 32, provisional 62,342, contaminatedDynamic 92,120 (+64, under its ratchet). Since a frame
        // whose still rows lie below rows only the page explains has no band, frame 57 has none either: 640
        // px of the carousel under the expanding header move from contaminatedDynamic to contaminatedOverlay (17,944, all
        // but 32 of it unobservable; contaminatedDynamic 91,480), the same pixels, recoverable and provisional unchanged.
        // Those provisional figures are the render pass's own count; maxProvisional bounds the bits left in the final
        // tiles, after the reveal stage: 144.
        expect: expect({
          fragments: { body: 0 },
          maxContaminatedOverlay: 18170,
          maxContaminatedOverlayRecoverable: 34,
          maxContaminatedOverlayUnobservable: 91824,
          maxContaminatedDynamic: 96659,
          maxProvisional: 144,
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'glass-tab-bar': {
      // Frosted-glass bars at both ends of a phone screen (new_ip_9's tab bar, new_ip_3's navigation bar): the page
      // scrolls under them and shows through a 15 px box blur over a light tint, 20 % at the screen's edge and more
      // towards the page (45 % at the header's lower edge, 30 % at the tab bar's upper edge), with the bars' own marks
      // opaque on top and still in every frame: status marks (time, Dynamic Island, signal, Wi-Fi, battery), two
      // buttons and the title; five tabs (line icons over labels) and the home indicator. With the learner's row
      // votes (standing still / following the page, per sampled pixel and informative frame) the status rows give
      // 0.37 / 0.13 on average, the tab bar's 0.18 / 0.17 (its icon and label rows up to 0.83 / 0.002), the page
      // 0.012 / 0.34; new_ip_9's status bar gives 0.26–0.52 / 0.06–0.22, its tab bar 0.27–0.45 / 0.02–0.2 and its page
      // about 0.01 / 0.24 (the same votes, emulated on its frames). What shows through is not page content: the print
      // holds the page from the clear area between the bars only. Ideal: both bars are fixed canvases (kept as of
      // frame 0, as `live-bar`), the page is one canvas with nothing of the glass in it.
      const PW = 390, PH = 844, TOP = 100, TAB = 116;
      const world = makeWorld(PW, 4000, 271, 'cards');
      const path = jitter(linearPath([{ x: 0, y: 200 }, { x: 0, y: 1500 }, { x: 0, y: 1300 }, { x: 0, y: 2900 }], [50, 10, 50]), 27, 1, 5);
      const layer: Layer = { id: 'body', viewport: { x: 0, y: TOP, width: PW, height: PH - TOP - TAB }, world, path };
      const dark: RGB = [20, 20, 24];
      return {
        name,
        description: '毛玻璃导航栏与 tab bar：页面在它们下面滚动、模糊透出，栏上的图标文字不动；透出来的不是长图内容。',
        width: PW,
        height: PH,
        background: [251, 250, 246],
        layers: [layer],
        overlays: [
          glassBar(
            'header',
            { x: 0, y: 0, width: PW, height: TOP },
            () => layer,
            (band) => {
              statusMarks(band, PW, 2711, dark);
              // The navigation row: a back button and an action button (glass circles holding line icons), the title.
              for (const x of [16, PW - 52]) {
                band.fill({ x, y: 54, width: 36, height: 36 }, [232, 232, 236]);
                lineIcon(band, { x: x + 8, y: 62, width: 20, height: 20 }, 2714 + x, dark);
              }
              band.textLine(140, 62, 110, 2712, dark, 1.3);
              band.fill({ x: 0, y: TOP - 1, width: PW, height: 1 }, [205, 205, 208]);
            },
            'top',
            [.2, .45],
          ),
          glassBar(
            'tabs',
            { x: 0, y: PH - TAB, width: PW, height: TAB },
            () => layer,
            (band) => {
              band.fill({ x: 0, y: 0, width: PW, height: 1 }, [205, 205, 208]);
              // Five tabs (line icon over a label), the selected one on a lighter capsule, and the home indicator.
              band.fill({ x: 8, y: 8, width: 70, height: 56 }, [226, 232, 244]);
              for (let k = 0; k < 5; k++) {
                const colour: RGB = k ? [142, 142, 147] : [10, 132, 255];
                lineIcon(band, { x: 28 + k * 76, y: 14, width: 30, height: 26 }, 2717 + k, colour);
                band.textLine(22 + k * 76, 46, 42, 2713 + k, colour, .8);
              }
              band.fill({ x: 128, y: TAB - 14, width: 134, height: 5 }, dark);
            },
            'bottom',
            [.2, .3],
          ),
        ],
        frames: frames(path.length),
        // Regions as first measured: besides the page's empty 20 px side margins, the header (0–96) is a region of its
        // own, fixed because its cells hardly move (`regions/construct.rs`, activity under 8 % of the page's; without
        // that rule the stationary-region rule below makes it fixed all the same), and the tab bar (720–844) is a
        // second region that moves with the page it shows but whose sampled pixels stand still more often than they
        // follow it, which the stationary-region rule turns fixed (docs/ARCHITECTURE.md §十,
        // `freeze_stationary_regions`; without it the tab bar is a second scroll layer, MULTIPLE_SCROLL_LAYERS and 30
        // LOW_CONFIDENCE_PLACEMENT, as on new_ip_9). One page canvas. The vote band (`bands.rs::detect_bands`) finds
        // nothing: the votes take rows 0–4 only, under its 6-row minimum. Before the marks, with the glass as clear at
        // the screen's edge as anywhere and flat blocks for icons, the glass rows followed the page as often as the
        // page itself, the top bar was learned as page (35,000 px seen through it on the print) and the tab bar as a
        // second moving region with two canvases (UNPLACED_FRAGMENT). Still a limitation: the regions follow analysis
        // cells, so the glass rows 96–100 stay on the print (invented 1,400), and the fixed canvases do not keep frame
        // 0's glass. Ratchets are the measured values +5 %. Ideal: invented 0, both bars fixed canvases as of frame 0.
        expect: expect({
          fragments: { body: 0 },
          limitation: true,
          maxInvented: 1470,
          maxProvisional: 8,
          diagnostics: {
            present: [],
            absent: ['UNPLACED_FRAGMENT', 'MULTIPLE_SCROLL_LAYERS', 'LOW_CONFIDENCE_PLACEMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'],
          },
        }),
      };
    }
    case 'glass-tall-header': {
      // A messaging app's tall glass header (new_ip_3's top, new_ip_2's): the status bar, a strip of bare glass, then
      // the contact's avatar between a back and a call button, and the name capsule under it, 160 px in all. The
      // glass is almost opaque at the screen's edge and shows the scrolling page ever more clearly downwards (15 % to
      // 85 %, blurred), so no row passes the change test and the bare strip follows the page more often than it
      // stands still. The band comes from the row votes over the status rows (`bands.rs::detect_bands`) and reaches
      // the avatar and the capsule only through the rows those objects hold (`last_row_of_fixed_objects`, across the
      // 16 px of bare glass). What shows through is not page content. Ideal: the header is one fixed canvas, the
      // page canvas holds none of it.
      const PW = 390, PH = 844, TOP = 180, AT = 92;
      const world = makeWorld(PW, 4000, 293, 'cards');
      const path = jitter(linearPath([{ x: 0, y: 200 }, { x: 0, y: 1500 }, { x: 0, y: 1300 }, { x: 0, y: 2900 }], [50, 10, 50]), 29, 1, 5);
      const layer: Layer = { id: 'body', viewport: { x: 0, y: TOP, width: PW, height: PH - TOP }, world, path };
      const dark: RGB = [20, 20, 24];
      return {
        name,
        description: '高的毛玻璃页首：状态栏、头像、名字胶囊与按钮都不动，下半段透出页面越来越清楚；透出来的不是长图内容。',
        width: PW,
        height: PH,
        background: [251, 250, 246],
        layers: [layer],
        overlays: [
          glassBar(
            'header',
            { x: 0, y: 0, width: PW, height: TOP },
            () => layer,
            (band) => {
              statusMarks(band, PW, 2931, dark);
              // The Dynamic Island's lighter rim, which stands still against the glass above it.
              band.fill({ x: Math.round(PW / 2) - 60, y: 10, width: 120, height: 1 }, [70, 70, 74]);
              // Back and call buttons (glass circles holding line icons) beside the avatar.
              for (const x of [14, PW - 58]) {
                band.fill({ x, y: AT + 4, width: 44, height: 44 }, [232, 232, 236]);
                lineIcon(band, { x: x + 10, y: AT + 14, width: 24, height: 24 }, 2932 + x, dark);
              }
              // The avatar: a photo-like disc of a few tones.
              for (let y = 0; y < 64; y++) {
                for (let x = 0; x < 64; x++) {
                  const dx = x - 31.5, dy = y - 31.5;
                  if (dx * dx + dy * dy > 32 * 32) continue;
                  const tone = (Math.floor(x / 8) + Math.floor(y / 8)) % 3;
                  band.set(PW / 2 - 32 + x, AT + y, tone === 0 ? [176, 132, 104] : tone === 1 ? [120, 86, 70] : [214, 178, 150]);
                }
              }
              // The name capsule under it.
              band.fill({ x: PW / 2 - 70, y: AT + 68, width: 140, height: 24 }, [236, 236, 240]);
              band.textLine(PW / 2 - 58, AT + 73, 116, 2934, dark, 1);
            },
            'top',
            [.2, 1],
          ),
        ],
        frames: frames(path.length),
        // Regions as first measured, with the walk across rows that hold fixed objects: one page region from y 175 and
        // the header a fixed band 0–175. The walk takes the status rows (0–44, standing still 0.29–0.50 against
        // 0.06–0.17 per sampled pixel and informative frame) and stops at the bare glass (0.03–0.17 against 0.25–0.30);
        // the band reaches the avatar, the buttons and the capsule (to 175) only by the objects' extension across the
        // 16 px of bare glass. A guard: with the vote walk off the header splits off a region that is not one band, the
        // page region starts at 48 and invented rises to 29,276; with the extension off the band is 0–39, the avatar
        // and a button become fixed regions of their own and invented is 34,842; the stationary-region and low-activity
        // rules (`merge.rs::freeze_stationary_regions`, `construct.rs`) change nothing here. Still a limitation: the
        // band ends at the capsule's last fixed row, so the glass's last 5 rows stay on the print (invented 1,965).
        // Ratchets are the measured values +5 %. Ideal: invented 0, the header fixed to 180.
        expect: expect({
          fragments: { body: 0 },
          limitation: true,
          maxInvented: 2064,
          maxMismatched: 12,
          maxProvisional: 1735,
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'sticky-toc-later': {
      // A docs page on a desktop browser (new_mac_3): a full-bleed hero first, then an article column; for the last third
      // of the recording a table of contents is pinned in the left margin (part of the viewport's height), not moving
      // with the page. Full-bleed bands and margin notes keep the margin moving page content; every page pixel under the
      // TOC was seen clean further down the screen before it got there. Ideal: nothing of the TOC on the page canvas.
      const DW = 864, DH = 560, CHROME = 56, n = 150, TOC_FROM = 100;
      const world = new World(DW, 4300), random = rng(281);
      world.picture({ x: 0, y: 0, width: DW, height: 460 }, 2811);
      for (let y = 500; y < 4300 - 80;) {
        const roll = random();
        if (roll < .1) {
          // Full-bleed bands and margin notes keep the left margin moving page content, as on the real page.
          world.picture({ x: 0, y, width: DW, height: Math.min(110, 4300 - y - 8) }, Math.floor(random() * 1e9));
          y += 126;
        } else if (roll < .2) {
          world.paragraph(24, y, 200, 3, Math.floor(random() * 1e6), .85);
          y += world.paragraph(260, y, 560, 3, Math.floor(random() * 1e6)) + 12;
        } else if (roll < .3) {
          world.textLine(260, y, 380, Math.floor(random() * 1e6), [30, 34, 30], 1.8);
          y += 40;
        } else if (roll < .4) {
          const h = 120 + Math.floor(random() * 100);
          world.picture({ x: 260, y, width: 560, height: Math.min(h, 4300 - y - 8) }, Math.floor(random() * 1e9));
          y += h + 16;
        } else {
          y += world.paragraph(260, y, 560, 2 + Math.floor(random() * 5), Math.floor(random() * 1e6)) + 12;
        }
      }
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 3500 }], [n - 1]);
      const tocRect = { x: 24, y: CHROME + 48, width: 196, height: 300 }, toc = new World(tocRect.width, tocRect.height, [243, 243, 240]);
      toc.stroke({ x: 0, y: 0, width: tocRect.width, height: tocRect.height }, [214, 214, 210]);
      toc.textLine(14, 12, 110, 2812, [30, 34, 30], 1.2);
      for (let k = 0; k < 12; k++) toc.textLine(14 + (k % 3 ? 12 : 0), 44 + k * 21, 120 + (k * 37) % 50, 2813 + k, [90, 94, 90], .85);
      toc.fill({ x: 4, y: 44 + 3 * 21, width: 3, height: 14 }, [10, 110, 220]);
      const tocOverlay: Overlay = {
        id: 'toc',
        kind: 'dynamic',
        draw: (frame, index) => {
          if (index < TOC_FROM) return [];
          for (let y = 0; y < tocRect.height; y++) {
            frame.data.set(
              toc.data.subarray(y * tocRect.width * 4, (y + 1) * tocRect.width * 4),
              ((tocRect.y + y) * frame.width + tocRect.x) * 4,
            );
          }
          return [tocRect];
        },
      };
      return {
        name,
        description: '桌面文档页：先是满版大图，最后三分之一时间左侧出现钉在屏幕上的目录（部分高度）；目录不属于页面。',
        width: DW,
        height: DH,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: CHROME, width: DW, height: DH - CHROME }, world, path }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: DW, height: CHROME }, 282), tocOverlay],
        frames: frames(n),
        // Measured on main (c65e33e): 39,231 px of the TOC stay on the page canvas, every one of them over page content
        // seen clean before the TOC arrived (recoverable); 7,774 px are left provisional. Since a frame whose still rows
        // lie below rows only the page explains has no sticky band, frames 147 and 149 no longer take the TOC's rows
        // below scrolling text for a band from the region's top: 37,393 and 6,539. Ratchets are those +5 %. Ideal: contaminatedOverlay 0.
        // The provisional figures are the render pass's own count; maxProvisional bounds the bits left in the final tiles: 816.
        expect: expect({
          fragments: { body: 0 },
          maxContaminatedOverlay: 39263,
          maxContaminatedOverlayRecoverable: 39263,
          maxProvisional: 816,
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'hover-card-grow': {
      // A low-contrast card (13 levels darker than the page) on a desktop page (new_mac_2): as it crosses the middle of
      // the screen a hover animation scales it about its centre over eight frames, 636 → 828 px wide and 240 → 314 px
      // tall, and it stays scaled. Rows pass the screen's middle while it grows, so rows taken from different frames
      // would record different widths, the staircase seen on the real recording. Ideal: the card as of one moment (the
      // `atomic` dynamic's torn count is 0). The text inside does not scale here, so the pixels stay exact.
      const DW = 864, DH = 560, CHROME = 56, n = 105, GROW_FROM = 50, GROW = 8;
      const world = makeWorld(DW, 3200, 291, 'article');
      const card = { y: 1500, height: 240 }, narrow = 636, wide = 828, page: RGB = [251, 250, 246], tone: RGB = [238, 237, 233];
      world.fill({ x: 0, y: card.y - 64, width: DW, height: card.height + 128 }, page);
      world.fill({ x: (DW - narrow) / 2, y: card.y, width: narrow, height: card.height }, tone);
      world.textLine((DW - narrow) / 2 + 40, card.y + 30, 300, 2911, [30, 34, 30], 1.6);
      world.paragraph((DW - narrow) / 2 + 40, card.y + 80, narrow - 80, 5, 2912);
      const tall = card.height + 2 * Math.round(card.height * (wide - narrow) / narrow / 2), padY = (tall - card.height) / 2;
      const grow: NonNullable<Layer['dynamics']>[number] = {
        rect: { x: (DW - wide) / 2, y: card.y - padY, width: wide, height: tall },
        atomic: true,
        draw: (scratch, frame) => {
          const t = Math.min(1, Math.max(0, (frame - GROW_FROM + 1) / GROW));
          const w = Math.round(narrow + (wide - narrow) * t), h = Math.round(card.height + (tall - card.height) * t);
          // Whole pixels only: World.fill takes integer rectangles.
          const sx = Math.floor((w - narrow) / 2), sy = Math.floor((h - card.height) / 2), ex = (wide - narrow) / 2;
          const left = ex - sx, top = padY - sy;
          scratch.fill({ x: left, y: top, width: w, height: sy }, tone);
          scratch.fill({ x: left, y: padY + card.height, width: w, height: h - card.height - sy }, tone);
          scratch.fill({ x: left, y: padY, width: sx, height: card.height }, tone);
          scratch.fill({ x: ex + narrow, y: padY, width: w - narrow - sx, height: card.height }, tone);
        },
      };
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 2600 }], [n - 1]);
      return {
        name,
        description: '低对比卡片在滚入视野时被 hover 动画八帧内左右展宽，之后不变：卡片要整张取同一时刻，不拼出阶梯。',
        width: DW,
        height: DH,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: CHROME, width: DW, height: DH - CHROME }, world, path, dynamics: [grow] }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: DW, height: CHROME }, 292)],
        frames: frames(n),
        // Measured on main (c65e33e): the whole card as of its last moment, torn 0 — this scenario does not reproduce the
        // real staircase (test-results/opt-20261018/synth/REPORT.md) and guards the behaviour instead. The scaled card
        // differed from the unscaled page by 105,696 px, which the page-space dynamic is allowed to keep; since the
        // reveal ranks moments that overflow their component below clean ones it is 62,820 (+5 % here).
        expect: expect({
          fragments: { body: 0 },
          maxContaminatedDynamic: 65961,
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'map-pan-chips': {
      // A vector map panned on a phone (new_ip_7): diagonal drags, flings that decelerate by a constant ratio (so the
      // rounded per-frame steps are irregular), and pauses. A status bar, a search field and a row of filter chips float
      // over the top 154 px of the map, pinned to the screen, with the map showing between the chips. Ideal: the status
      // bar and the search field are fixed canvases, the map one canvas with nothing of the chips in it.
      const PW = 390, PH = 844, TOP = 44;
      const world = mapWorld(1800, 2400, 301);
      const path: Point[] = [];
      let x = 700, y = 900;
      const step = (dx: number, dy: number) => {
        x += dx, y += dy;
        path.push({ x: Math.round(x), y: Math.round(y) });
      };
      path.push({ x, y });
      const drag = (frames: number, dx: number, dy: number) => {
        for (let i = 0; i < frames; i++) step(dx, dy);
      };
      const fling = (frames: number, dx: number, dy: number, decay: number) => {
        for (let i = 0; i < frames; i++) step(dx * decay ** i, dy * decay ** i);
      };
      drag(14, -9, 14);
      fling(22, -26, 40, .86);
      drag(8, 0, 0);
      drag(12, 18, -6);
      fling(20, 34, -12, .85);
      drag(6, 0, 0);
      drag(16, -12, -18);
      fling(18, -20, -30, .87);
      const search = { x: 16, y: 54, width: 296, height: 48 };
      const chips = [{ x: 16, width: 84 }, { x: 116, width: 92 }, { x: 226, width: 80 }, { x: 322, width: 68 }].map((c) => ({
        x: c.x,
        y: 112,
        width: c.width,
        height: 34,
      }));
      const floating: Overlay = {
        id: 'search',
        kind: 'fixed',
        draw: (frame) => {
          fillRGBA(frame, search, [255, 255, 255]);
          fillRGBA(frame, { x: search.x, y: search.y + search.height - 2, width: search.width, height: 2 }, [210, 210, 214]);
          fillRGBA(frame, { x: search.x + 14, y: search.y + 14, width: 20, height: 20 }, [66, 133, 244]);
          fillRGBA(frame, { x: search.x + 48, y: search.y + 19, width: 150, height: 10 }, [112, 117, 122]);
          fillRGBA(frame, { x: search.x + search.width - 40, y: search.y + 10, width: 28, height: 28 }, [94, 151, 108]);
          chips.forEach((c, k) => {
            fillRGBA(frame, c, [255, 255, 255]);
            fillRGBA(frame, { x: c.x, y: c.y + c.height - 2, width: c.width, height: 2 }, [210, 210, 214]);
            fillRGBA(
              frame,
              { x: c.x + 10, y: c.y + 10, width: 14, height: 14 },
              [[219, 68, 55], [66, 133, 244], [15, 157, 88], [244, 160, 0]][k] as RGB,
            );
            fillRGBA(frame, { x: c.x + 30, y: c.y + 13, width: c.width - 42, height: 8 }, [60, 64, 67]);
          });
          return [search, ...chips];
        },
      };
      return {
        name,
        description:
          '手机上平移矢量地图：斜向拖动、按比例减速的甩动（取整后步长不规则）、停顿；状态栏、搜索框和一排筛选 chips 浮在地图上方钉在屏幕上。',
        width: PW,
        height: PH,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: 0, width: PW, height: PH }, world, path }],
        overlays: [fixedBand('status', { x: 0, y: 0, width: PW, height: TOP }, 302, [32, 33, 36]), floating],
        frames: frames(path.length),
        // Measured on main (c65e33e): the search field and chips were not learned as fixed; their 148 px band became a
        // second moving region (MULTIPLE_SCROLL_LAYERS) holding the map seen between the chips. Since a region
        // whose pixels mostly stay put is frozen into fixed UI, a fixed canvas covers `search`, but that canvas
        // is the whole 148 px band, map seen between the chips included, so its tiles carry temporal conflicts (173)
        // where a pure chrome band would carry none: a known limitation of rectangular region masks. The map's own
        // region is exact.
        expect: expect({
          limitation: true,
          fragments: { body: 0 },
          diagnostics: { present: [], absent: ['PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'minimap-thumb':
    case 'thumb-beside-page':
    case 'thumb-beside-margin': {
      // A scrollbar thumb near the window's right edge, 4 px wide, moving 2–3 px a frame while the page scrolls 16: its
      // columns move in most frames but never with the page. A walk in from the right edge that stops at the first
      // moving column stops at it, and the blank strip outside it holds no structure, so there is no right band.
      // - minimap-thumb (new_mac_4, a code editor): inside the thumb a minimap stands still beside the editor pane.
      //   Ideal: one fixed band holding the minimap and the thumb; the page canvas holds the editor only.
      // - thumb-beside-page (pub_1): inside the thumb is the page itself, its right part sparse margin notes that
      //   follow the page. Ideal: no right band; the page canvas holds every column of the page.
      // - thumb-beside-margin (own_c): inside the thumb a 92 px blank page margin with a resting pointer and a small
      //   button floating over it. Ideal: no right band either.
      const THUMB_X = 608, THUMB_W = 4, THUMB_H = 40, PANE = name === 'minimap-thumb' ? 556 : W;
      const span = 2400, travel = H - HEADER - THUMB_H;
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 1200 }, { x: 0, y: 1000 }, { x: 0, y: span }], [75, 12, 88]);
      path.splice(60, 0, ...Array(6).fill(path[60]));
      const world = new World(PANE, span + H, [251, 250, 246]),
        random = rng(name === 'minimap-thumb' ? 291 : name === 'thumb-beside-page' ? 292 : 293);
      const textRight = name === 'minimap-thumb' ? PANE - 4 : name === 'thumb-beside-page' ? 556 : 516;
      for (let y = 24; y < world.height - 60;) {
        const roll = random();
        if (roll < .2) {
          world.picture({ x: 20, y, width: textRight - 20, height: 90 }, Math.floor(random() * 1e9));
          y += 104;
        } else {
          y += world.paragraph(20, y, textRight - 20, 2 + Math.floor(random() * 4), Math.floor(random() * 1e6)) + 14;
        }
        if (name === 'thumb-beside-page' && random() < .25) world.textLine(562, y, 40, Math.floor(random() * 1e6), [90, 94, 90], .8);
      }
      const thumb: Overlay = {
        id: 'thumb',
        kind: 'dynamic',
        draw: (frame, index) => {
          const r = { x: THUMB_X, y: HEADER + Math.round(path[index].y / span * travel), width: THUMB_W, height: THUMB_H };
          fillRGBA(frame, r, [96, 96, 96]);
          return [r];
        },
      };
      const overlays: Overlay[] = [fixedBand('header', { x: 0, y: 0, width: W, height: HEADER }, 294), thumb];
      if (name === 'minimap-thumb') {
        // The minimap: the code condensed to 2 px bars, standing still (a long file's minimap barely moves).
        const map = { x: PANE, y: HEADER, width: 44, height: H - HEADER }, mini = new World(map.width, map.height, [238, 238, 242]);
        for (let y = 4; y < map.height - 4; y += 3) {
          mini.fill({ x: 4, y, width: 6 + Math.floor(random() * 32), height: 2 }, [112, 118, 136]);
        }
        overlays.push({
          id: 'minimap',
          kind: 'fixed',
          draw: (frame) => {
            for (let y = 0; y < map.height; y++) {
              frame.data.set(mini.data.subarray(y * map.width * 4, (y + 1) * map.width * 4), ((map.y + y) * frame.width + map.x) * 4);
            }
            return [map];
          },
        });
      }
      if (name === 'thumb-beside-margin') {
        overlays.push(floatingButton({ x: 556, y: H - 70, width: 36, height: 36 }));
        overlays.push(
          cursor((i) => i < 40 ? { x: 560, y: 160 } : i < 50 ? { x: 560 - (i - 40) * 2, y: 160 + (i - 40) * 12 } : { x: 540, y: 280 }),
        );
      }
      return {
        name,
        description: name === 'minimap-thumb'
          ? '代码编辑器：右侧缩略图不动，最外侧滚动条滑块随滚动移动；缩略图与滑块都是屏幕固定界面，不属于页面。'
          : name === 'thumb-beside-page'
          ? '滚动条滑块紧贴页面：滑块内侧是跟着页面走的稀疏旁注，不是固定栏。'
          : '滚动条滑块内侧是空白页边，上面停着鼠标指针和一个浮动按钮，不是固定栏。',
        width: W,
        height: H,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: HEADER, width: PANE, height: H - HEADER }, world, path }],
        overlays,
        frames: frames(path.length),
        // Measured on 6947e94 and since a walk may cross a thumb (the same): the thumb's pixels left on the page canvas
        // beside the page (576, 312 recoverable, the other 264 never seen clean; provisional 136) and in the margin
        // (480: 348, 132; provisional 56). Ratchets are those +5 % (the unobservable share exactly), except maxProvisional,
        // which bounds the provisional bits left in the final tiles (60 and 28), not the render pass's count. On 6947e94 the
        // strip beyond the editor was frozen as a fixed region of its own, cut at an analysis cell (x 552), whose canvas
        // held the moving thumb and reported 25 temporal conflicts; the band walk now takes minimap and thumb as a right
        // band from the minimap's edge (x 556), with none.
        expect: expect({
          fragments: { body: 0 },
          ...(name === 'thumb-beside-page'
            ? {
              maxContaminatedOverlay: 605,
              maxContaminatedOverlayRecoverable: 328,
              maxContaminatedOverlayUnobservable: 264,
              maxProvisional: 60,
            }
            : name === 'thumb-beside-margin'
            ? {
              maxContaminatedOverlay: 504,
              maxContaminatedOverlayRecoverable: 366,
              maxContaminatedOverlayUnobservable: 132,
              maxProvisional: 28,
            }
            : {}),
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'sticky-toc-fade':
    case 'sticky-toc-duty-25':
    case 'sticky-toc-duty-31':
    case 'sticky-toc-duty-40':
    case 'sticky-toc-title': {
      // A docs page on a desktop browser (new_mac_3): an article column with a table of contents pinned in the left
      // margin for part of the recording, in dark grey text (about 130 levels under its pale box), over a margin that is
      // flat page colour. It appears and disappears several times, fading over 6 frames each way, so it covers its part
      // of the screen in only some of the frames (31 % on new_mac_3; 25, 31 and 40 % in the duty variants).
      // - sticky-toc-fade: 31 %, and the scroll pauses while the TOC fades out, so a paused run's last frame has it
      //   half faded.
      // - sticky-toc-title: the recording starts without the TOC on a page whose title runs across the TOC's columns;
      //   until the TOC first appears those title rows are seen only there. Freezing the TOC's block for the whole
      //   recording cuts the title out of the page canvas (maxMissing stays 0).
      // Ideal: nothing of the TOC on the page canvas (contaminatedOverlay 0), nothing of the page missing.
      const DW = 864, DH = 560, CHROME = 56, n = 210;
      // Ratchets (contaminatedOverlay, all of it recoverable; provisional): see the measurement note below.
      const measured: Record<string, [number, number]> = {
        'sticky-toc-fade': [0, 0],
        'sticky-toc-duty-25': [0, 0],
        'sticky-toc-duty-31': [0, 0],
        'sticky-toc-duty-40': [0, 0],
        'sticky-toc-title': [3343, 0],
      };
      const duty = name === 'sticky-toc-duty-25' ? .25 : name === 'sticky-toc-duty-40' ? .4 : .31;
      const title = name === 'sticky-toc-title', paused = name === 'sticky-toc-fade';
      const world = new World(DW, 4300), random = rng(name === 'sticky-toc-title' ? 311 : 312);
      let y = 40;
      if (title) {
        // The page's title block runs from the left edge across the TOC's columns.
        world.textLine(24, 40, 620, 3111, [30, 34, 30], 2.4);
        world.picture({ x: 24, y: 110, width: 780, height: 220 }, 3112);
        y = 360;
      }
      for (; y < 4300 - 80;) {
        const roll = random();
        if (roll < .12) {
          // Margin notes and full-bleed figures keep the left margin page content.
          world.paragraph(24, y, 200, 3, Math.floor(random() * 1e6), .85);
          y += world.paragraph(260, y, 560, 3, Math.floor(random() * 1e6)) + 12;
        } else if (roll < .2) {
          world.picture({ x: 0, y, width: DW, height: 110 }, Math.floor(random() * 1e9));
          y += 126;
        } else if (roll < .35) {
          const h = 120 + Math.floor(random() * 100);
          world.picture({ x: 260, y, width: 560, height: Math.min(h, 4300 - y - 8) }, Math.floor(random() * 1e9));
          y += h + 16;
        } else {
          y += world.paragraph(260, y, 560, 2 + Math.floor(random() * 5), Math.floor(random() * 1e6)) + 12;
        }
      }
      // The TOC's schedule: four visits whose plateaus plus half their fades add up to `duty` of the frames; the first
      // starts at frame 40 when the page title must be seen first, else at 20.
      const FADE = 6, visits = 4, first = title ? 44 : 20;
      const plateau = Math.round((duty * n) / visits) - FADE, gap = Math.floor((n - first - visits * (plateau + 2 * FADE)) / visits);
      const alphaAt: number[] = Array(n).fill(0);
      for (let v = 0, at = first; v < visits; v++, at += plateau + 2 * FADE + gap) {
        for (let k = 0; k < FADE; k++) {
          if (at + k < n) alphaAt[at + k] = (k + 1) / (FADE + 1);
          if (at + FADE + plateau + k < n) alphaAt[at + FADE + plateau + k] = 1 - (k + 1) / (FADE + 1);
        }
        for (let k = 0; k < plateau; k++) if (at + FADE + k < n) alphaAt[at + FADE + k] = 1;
      }
      // Pauses: in the fade variant the page stands still for 4 frames from the middle of each fade-out.
      const steps: number[] = [];
      for (let i = 0; i < n; i++) {
        const fadingOut = alphaAt[i] > 0 && alphaAt[i] < 1 && i > 0 && alphaAt[i] < alphaAt[i - 1];
        steps.push(paused && fadingOut && alphaAt[i] < .6 ? 0 : 17);
      }
      const path: Point[] = [];
      for (let i = 0, at = 0; i < n; i++) {
        if (i) at += steps[i];
        path.push({ x: 0, y: Math.min(at, 4300 - (DH - CHROME)) });
      }
      const tocRect = { x: 24, y: CHROME + 48, width: 196, height: 300 }, toc = new World(tocRect.width, tocRect.height, [250, 247, 244]);
      for (let k = 0; k < 13; k++) toc.textLine(14 + (k % 3 ? 12 : 0), 12 + k * 21, 120 + (k * 37) % 50, 3120 + k, [113, 111, 107], .85);
      const tocOverlay: Overlay = {
        id: 'toc',
        kind: 'dynamic',
        draw: (frame, index) => {
          const a = alphaAt[index];
          if (!a) return [];
          for (let y = 0; y < tocRect.height; y++) {
            for (let x = 0; x < tocRect.width; x++) {
              const o = ((tocRect.y + y) * frame.width + tocRect.x + x) * 4, m = (y * tocRect.width + x) * 4;
              for (let c = 0; c < 3; c++) frame.data[o + c] = Math.round(frame.data[o + c] * (1 - a) + toc.data[m + c] * a);
            }
          }
          return [tocRect];
        },
      };
      return {
        name,
        description: title
          ? '桌面文档页：开头没有目录，页面标题横跨目录所在的列；之后目录多次淡入淡出、只在部分帧里钉在左侧。'
          : `桌面文档页：左侧目录多次淡入淡出，约 ${Math.round(duty * 100)}% 的帧里钉在屏幕上，下面是平坦的页边${
            paused ? '；目录淡出时滚动停下' : ''
          }。`,
        width: DW,
        height: DH,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: CHROME, width: DW, height: DH - CHROME }, world, path }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: DW, height: CHROME }, 313), tocOverlay],
        frames: frames(n),
        // Measured on 6947e94: every TOC pixel left on the page canvas sits over page content seen clean elsewhere
        // (recoverable): fade 16,176, duty 25 % 3,376, 31 % 560, 40 % 0, title 16,328; provisional 96, 158, 420, 308,
        // 345. The page title is never cut out (missing 0). Since a frame whose still rows lie below rows only the page
        // explains has no sticky band, the TOC's rows below scrolling text are no longer taken for a band from the top (duty 31 %
        // frame 175, fade frame 35, title frames 92–98, 138, 140), so the page rows above them are written again:
        // fade 16,048, duty 25 % 3,376, 31 % 0, 40 % 0, title 16,224; provisional 0, 158, 324, 212, 12. Since region
        // learning names the TOC as a candidate sticky block and each observation whose page motion does not explain it
        // excludes it (faint fading frames included): 0 everywhere but title 3,184 (the pale box's edge, 1–3 levels off
        // the page, outside the block's cells); the render pass's provisional flags 0, 150, 372, 380, 0. Duty 31 % and
        // 40 % rise: the frames that now exclude the TOC (the faintest fading ones; and in 40 %, frames 36, 38, 40, 86
        // and 87, which come through the anchor while the TOC throws odometry off) no longer heal the render pass's
        // flags there. Those figures are the render pass's own count; no provisional bit is left in any of these final
        // tiles, which is what maxProvisional bounds. Ratchets are the measured values +5 %. Ideal: contaminatedOverlay 0.
        expect: expect({
          fragments: { body: 0 },
          maxContaminatedOverlay: measured[name][0],
          maxContaminatedOverlayRecoverable: measured[name][0],
          maxProvisional: measured[name][1],
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
        }),
      };
    }
    case 'fixture': {
      // Small encoded-video fixture: 320×240, 32px fixed bar, 2D non-monotonic path with pauses, jitter and jumps.
      const world = makeWorld(900, 1300, 1337, 'cards', 3);
      const path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 210 }, { x: 100, y: 330 }, { x: 20, y: 100 }, { x: 0, y: 0 }], [10, 8, 10, 6]);
      path.push({ x: 0, y: 0 }, { x: 0, y: 0 }, { x: 1, y: 1 }, { x: 0, y: 0 }, { x: 0, y: 140 }, { x: 0, y: 141 }, { x: 0, y: 320 }, {
        x: 120,
        y: 410,
      });
      return {
        name,
        description: '编码测试样本：H.264 / VP9 容器解析与解码路径。',
        width: 320,
        height: 240,
        background: [251, 250, 246],
        layers: [{ id: 'body', viewport: { x: 0, y: 32, width: 320, height: 208 }, world, path }],
        overlays: [fixedBand('header', { x: 0, y: 0, width: 320, height: 32 }, 99)],
        frames: frames(path.length),
        expect: expect({ fragments: { body: 0 }, diagnostics: { present: [], absent: ['PROCESSING_ERROR'] } }),
      };
    }
    case 'map-sheet-corners': {
      // Google Maps' place sheet over a satellite map (new_ip_6, new_ip_7): a white sheet pinned to the bottom of the
      // screen whose top corners are rounded, so its first rows show the panning map at both ends and their mean change
      // stays above the change test's 0.9 while their middle stands still. Every pixel of the imagery changes as the map
      // pans. Ideal: the sheet's band starts at its top edge, and nothing of its white edge is burnt into the map.
      const PW = 390, PH = 844, SHEET = 180, R = 30;
      const world = new World(1800, 2400, [96, 110, 84]);
      for (let ty = 0, k = 0; ty < world.height; ty += 120) {
        for (let tx = 0; tx < world.width; tx += 120, k++) world.picture({ x: tx, y: ty, width: 120, height: 120 }, 9100 + k);
      }
      const path: Point[] = [];
      let x = 700, y = 900;
      const step = (dx: number, dy: number) => {
        x += dx, y += dy;
        path.push({ x: Math.round(x), y: Math.round(y) });
      };
      path.push({ x, y });
      const drag = (frames: number, dx: number, dy: number) => {
        for (let i = 0; i < frames; i++) step(dx, dy);
      };
      const fling = (frames: number, dx: number, dy: number, decay: number) => {
        for (let i = 0; i < frames; i++) step(dx * decay ** i, dy * decay ** i);
      };
      drag(14, -9, 14);
      fling(22, -26, 40, .86);
      drag(8, 0, 0);
      drag(12, 18, -6);
      fling(20, 34, -12, .85);
      drag(6, 0, 0);
      drag(16, -12, -18);
      fling(18, -20, -30, .87);
      const top = PH - SHEET;
      // The rows of the rounded corners: the sheet spans [inset, PW - inset) there.
      const inset = (d: number) => Math.round(R - Math.sqrt(R * R - (R - d) * (R - d)));
      const sheet: Overlay = {
        id: 'sheet',
        kind: 'fixed',
        draw: (frame) => {
          for (let d = 0; d < SHEET; d++) {
            const i = d < R ? inset(d) : 0;
            fillRGBA(frame, { x: i, y: top + d, width: PW - 2 * i, height: 1 }, [255, 255, 255]);
          }
          fillRGBA(frame, { x: PW / 2 - 24, y: top + 10, width: 48, height: 5 }, [200, 200, 204]);
          fillRGBA(frame, { x: 20, y: top + 40, width: 180, height: 16 }, [32, 33, 36]);
          fillRGBA(frame, { x: 20, y: top + 70, width: 120, height: 10 }, [112, 117, 122]);
          fillRGBA(frame, { x: PW - 60, y: top + 36, width: 36, height: 36 }, [66, 133, 244]);
          // The checked rects leave out the corners, where the map shows through.
          return [{ x: R, y: top, width: PW - 2 * R, height: R }, { x: 0, y: top + R, width: PW, height: SHEET - R }];
        },
      };
      return {
        name,
        description:
          '手机上平移卫星图：底部钉着一张白色地点卡片，卡片上缘是圆角，最上面几行两端露出地图、中间不动；影像每个像素都随平移变化。',
        width: PW,
        height: PH,
        background: [96, 110, 84],
        layers: [{ id: 'body', viewport: { x: 0, y: 0, width: PW, height: PH }, world, path }],
        overlays: [sheet],
        frames: frames(path.length),
        // Measured before the sheet's native edge was put at its rounded top: the band started 13 rows down (677), and
        // the sheet's white edge was burnt into the map: contaminatedOverlay 6,979 (2,789 recoverable), missing 36,
        // mismatched 54. Now the band starts at 664 and the map canvas is exact. The sheet's canvas holds the map seen
        // through its corners, 6 temporal conflicts there by construction.
        expect: expect({
          fragments: { body: 0 },
          diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'PROCESSING_ERROR', 'NONFINITE_POSE'] },
          maxFixedConflicts: 6,
        }),
      };
    }
    default:
      throw new Error(`Unknown scenario ${name}. Known: ${SCENARIO_NAMES.join(', ')}.`);
  }
}
