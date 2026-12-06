import type { CanvasMeta, Placement, Region } from '../types.ts';
import type { KV } from '../storage/db.ts';
import { iterate } from '../storage/db.ts';
import type { RegionAtlas } from '../core/layers.ts';
import { countCovered, pngTileCodec, type StoredTile, type TileIndex } from '../storage/tiles.ts';
import { type Layer, layerTranslation, renderFrame, type Scenario, viewportAt, World } from './world.ts';
export interface Observation {
  frame: number;
  time: number;
  decisions: {
    canvasId: string;
    placement: Placement;
    addedPixels: number;
    conflictPixels: number;
    uncertainPixels: number;
    skipped?: boolean;
  }[];
}
/** What the verifier needs from a finished run, whether it ran in Deno (MemoryKV) or in a browser (IndexedDB). */
export interface VerifiableRun {
  scenario: Scenario;
  store: KV;
  canvases: CanvasMeta[];
  observations: Observation[];
  regions: Region[];
  atlas: RegionAtlas;
  tileSize: number;
}
function overlapArea(
  a: { x: number; y: number; width: number; height: number },
  b: { x: number; y: number; width: number; height: number },
): number {
  return Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x)) *
    Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y));
}
/** The engine region that best matches a scenario layer's viewport. A nested layer (`Layer.parent`) matches the
 *  region the engine made a child of its parent's region; every other layer matches among the regions that are not
 *  children (a child shares its parent's rect). */
export function matchRegion(result: VerifiableRun, layer: Layer, kind: Region['kind'] = 'moving'): Region {
  if (layer.parent) {
    const parentLayer = result.scenario.layers.find((l) => l.id === layer.parent);
    if (!parentLayer) throw new Error(`Layer ${layer.id} names a parent ${layer.parent} the scenario does not have.`);
    const parent = matchRegion(result, parentLayer, kind);
    const child = result.regions.find((r) => r.kind === kind && r.parent === parent.id);
    if (!child) {
      throw new Error(`No ${kind} region is a child of ${parent.id} for the nested layer ${layer.id}.`);
    }
    return child;
  }
  const candidates = result.regions.filter((r) => r.kind === kind && !r.parent).map((r) => ({
    r,
    overlap: overlapArea(r.rect, layer.viewport),
  }))
    .sort((
      a,
      b,
    ) => b.overlap - a.overlap);
  if (!candidates.length || candidates[0].overlap <= 0) {
    throw new Error(
      `No ${kind} region overlaps layer ${layer.id}. Regions: ${
        JSON.stringify(result.regions.map((r) => ({ id: r.id, kind: r.kind, rect: r.rect })))
      }`,
    );
  }
  return candidates[0].r;
}
/** What a nested layer's parent shows at screen pixel (x, y) in `frame` under it: the parent's page there, or the
 *  background past its page's edge or outside its viewport (two panes side by side: the screen behind both). */
function parentUnder(scenario: Scenario, layer: Layer, frame: number): (x: number, y: number) => number | undefined {
  const parent = scenario.layers.find((l) => l.id === layer.parent);
  if (!parent) return () => undefined;
  const v = viewportAt(parent, frame), p = parent.path[frame], w = parent.world, data = w.at(frame);
  return (x, y) => {
    const inside = x >= v.x && y >= v.y && x < v.x + v.width && y < v.y + v.height;
    const wx = x - v.x + p.x, wy = y - v.y + p.y;
    const c = inside && wx >= 0 && wy >= 0 && wx < w.width && wy < w.height ? w.rgb(data, wx, wy) : scenario.background;
    return (c[0] << 16) | (c[1] << 8) | c[2];
  };
}
/** Whether a later layer of the scenario covers screen pixel (x, y) in `frame`: layers draw in order, so only the
 *  topmost one is visible there. */
function coveredByLater(scenario: Scenario, layer: Layer, frame: number, x: number, y: number): boolean {
  for (let i = scenario.layers.indexOf(layer) + 1; i < scenario.layers.length; i++) {
    const v = viewportAt(scenario.layers[i], frame);
    if (x >= v.x && y >= v.y && x < v.x + v.width && y < v.y + v.height) return true;
  }
  return false;
}
export interface FragmentReport {
  canvasId: string;
  /** Frames whose resolved observation ledger entry points at this canvas. */
  frames: number;
  /** Placement error per frame, relative to this fragment's own local origin (Infinity for magnified frames). */
  maxError: number;
  missing: number;
  invented: number;
  mismatched: number;
  /** Equal to contaminatedOverlay + contaminatedDynamic; a pixel under both counts as overlay only. */
  contaminated: number;
  /** The `contaminated` subset explained by a screen-space overlay (never moves with the page): FAB, scrollbar,
   *  cursor, toast. The world-consistency mask targets this at 0. */
  contaminatedOverlay: number;
  /** contaminatedOverlay pixels whose world position was NEVER observed clean (on screen and outside every
   *  overlay/dynamic rect at once) in any frame this canvas recorded — a genuine source-material limitation, not
   *  a detection gap. Bounded by `analyticUnobservable`. */
  contaminatedOverlayUnobservable: number;
  /** contaminatedOverlay pixels whose world position WAS observed clean at least once — a real miss the engine
   *  should have healed. The target is 0. */
  contaminatedOverlayRecoverable: number;
  /** Of `contaminatedOverlayUnobservable`, how many carry the tile's provisional bit — report-only (not a target
   *  yet): a permanently-unobservable pixel being at least flagged provisional is honest, even though it can
   *  never be healed outright. */
  unobservableProvisional: number;
  /** Property of the scenario alone (every ever-visible pixel of this canvas's region, not just the contaminated
   *  ones) that were never observed clean: the analytic ceiling `contaminatedOverlayUnobservable` must not exceed. */
  analyticUnobservable: number;
  /** The `contaminated` subset explained only by a page-space dynamic (animated widget, live counter, caret,
   *  playing video). Legitimately allowed to keep one moment (docs/ARCHITECTURE.md §七). */
  contaminatedDynamic: number;
  /** Pixels of an `atomic` dynamic that disagree with the single frame that best explains it (rows from other moments). */
  torn: number;
  covered: number;
  /** False when the fragment contains a magnified (zoom ≠ 1) frame: content is resampled, so only frame accounting
   *  and `CanvasMeta.observedPixels > 0` are meaningful; pixel-set/value checks are not attempted. */
  pixelChecked: boolean;
}
export interface LayerReport {
  regionId: string;
  mainCanvas: CanvasMeta;
  fragments: CanvasMeta[];
  framesOnMain: number;
  framesOnFragments: number;
  /** Textureless observations that were counted but not painted anywhere. */
  skipped: number;
  maxError: number;
  meanError: number;
  /** Placement error per frame placed on the main canvas (Infinity for magnified frames). */
  errors: number[];
  /** Pixels expected from geometry but absent from the canvas. */
  missing: number;
  /** Covered pixels outside any observed viewport. */
  invented: number;
  /** Covered pixels whose value matches no content version and that no overlay could explain. */
  mismatched: number;
  /** Covered pixels that differ from the page but were under an overlay or dynamic region in some observing frame.
   *  Equal to contaminatedOverlay + contaminatedDynamic; a pixel under both counts as overlay only. */
  contaminated: number;
  /** The `contaminated` subset explained by a screen-space overlay (`rendered.overlayRects`): a FAB, scrollbar,
   *  cursor or toast, which never moves with the page. The world-consistency mask targets this at 0. */
  contaminatedOverlay: number;
  /** See CanvasCheck: contaminatedOverlay pixels never observed clean on the main canvas — a source-material
   *  limitation. Bounded by `analyticUnobservable`. */
  contaminatedOverlayUnobservable: number;
  /** See CanvasCheck: contaminatedOverlay pixels observed clean at least once — the target is 0. */
  contaminatedOverlayRecoverable: number;
  /** Report-only: of `contaminatedOverlayUnobservable`, how many carry the provisional bit. */
  unobservableProvisional: number;
  /** The scenario-level ceiling `contaminatedOverlayUnobservable` must not exceed. */
  analyticUnobservable: number;
  /** The `contaminated` subset explained only by a page-space dynamic (`rendered.dynamicRects[layer.id]`): an
   *  animated widget, a live counter, a blinking caret, a playing video. Legitimately allowed to keep one moment. */
  contaminatedDynamic: number;
  /** See FragmentReport.torn. */
  torn: number;
  covered: number;
  /** Covered main-canvas pixels whose tile still carries the provisional bit at the end of the run, after the
   *  reveal stage: what `maxProvisional` bounds. `mainCanvas.provisionalPixels` is the render pass's own net count,
   *  taken before the reveal stage replaces flagged blocks, and can be far larger. */
  provisional: number;
  expected: number;
  /** Covered pixels where a nested layer (Layer.parent) covered this one, showing that layer as it was in one state
   *  of its own scroll: the state the most of them match. They are not counted as invented. */
  moment: number;
  /** Covered pixels where a nested layer covered this one that do not match that state. */
  momentMismatched: number;
  /** Body pixels the atlas assigned to this region (per frame). */
  regionPixels: number;
  /** Per-fragment ground-truth verification (every non-attached fragment of this layer's region). */
  fragmentReports: FragmentReport[];
}
interface CanvasCheck {
  errors: number[];
  missing: number;
  invented: number;
  mismatched: number;
  contaminated: number;
  contaminatedOverlay: number;
  contaminatedDynamic: number;
  contaminatedOverlayUnobservable: number;
  contaminatedOverlayRecoverable: number;
  unobservableProvisional: number;
  analyticUnobservable: number;
  torn: number;
  covered: number;
  /** Covered pixels whose tile still carries the provisional bit once the run is over (after the reveal stage). */
  provisional: number;
  expected: number;
  moment: number;
  momentMismatched: number;
  pixelChecked: boolean;
}
/** Verifies one canvas (main or fragment) of a layer's region against the generating world.
 *  `entries` are the resolved (post pose-graph-correction, post attachment-shift) placements of every frame that ended up on this
 *  canvas, in frame order. `originFrame` names the frame whose ACTUAL recorded placement defines this canvas's local origin — for
 *  the main canvas that is frame 0 of the layer (matching the engine's initial pose); for a fragment it is the fragment's first
 *  frame. The world position corresponding to local pose (0,0) is therefore `truePath[originFrame] - placement[originFrame]`, so the
 *  expected pose of any other frame f is `(truePath[f] - truePath[originFrame]) + placement[originFrame]` — exactly what the reviewer
 *  specified, generalised so a main canvas whose frame 0 was not placed at (0,0) is still checked correctly. */
async function verifyCanvas(
  result: VerifiableRun,
  layer: Layer,
  code: number,
  canvas: CanvasMeta,
  entries: { frame: number; placement: Placement }[],
  originFrame: number,
  tolerance: number,
): Promise<CanvasCheck> {
  const { scenario, atlas, store } = result, baseViewport = layer.viewport, W = scenario.width, worldW = layer.world.width;
  // Only scenarios with nested layers can have one layer drawn over another.
  const nested = scenario.layers.some((l) => l.parent);
  const origin = entries.find((e) => e.frame === originFrame);
  const originWorld = origin
    ? { x: layerTranslation(layer, originFrame).x - origin.placement.x, y: layerTranslation(layer, originFrame).y - origin.placement.y }
    : layerTranslation(layer, originFrame);
  const errors: number[] = [];
  for (const e of entries) {
    const zoom = layer.zoom?.[e.frame] ?? 1;
    errors.push(
      zoom !== 1 ? Infinity : Math.hypot(
        e.placement.x - (layerTranslation(layer, e.frame).x - originWorld.x),
        e.placement.y - (layerTranslation(layer, e.frame).y - originWorld.y),
      ),
    );
  }
  // A magnified frame resamples the page onto a different pixel grid; pixel identity against the lossless world is not
  // meaningful for a canvas that contains one, so only geometry (errors, above) and frame accounting are checked.
  if (entries.some((e) => (layer.zoom?.[e.frame] ?? 1) !== 1)) {
    return {
      errors,
      missing: 0,
      invented: 0,
      mismatched: 0,
      contaminated: 0,
      contaminatedOverlay: 0,
      contaminatedDynamic: 0,
      contaminatedOverlayUnobservable: 0,
      contaminatedOverlayRecoverable: 0,
      unobservableProvisional: 0,
      analyticUnobservable: 0,
      torn: 0,
      covered: 0,
      provisional: 0,
      expected: 0,
      moment: 0,
      momentMismatched: 0,
      pixelChecked: false,
    };
  }
  const b = canvas.bounds,
    bw = Math.max(1, Math.ceil(b.width) + 2),
    bh = Math.max(1, Math.ceil(b.height) + 2),
    bx = Math.floor(b.x) - 1,
    by = Math.floor(b.y) - 1;
  // Attribution is by VALUE, not merely by presence: a world pixel that ever sat under an overlay/dynamic rect in
  // some observing frame is not automatically "contamination" from that overlay/dynamic — a screen overlay's
  // path can incidentally sweep across a page-space dynamic's world footprint (or vice versa) without either one
  // being the actual source of a later mismatch there. So instead of two boolean sets, these record, per world
  // pixel, the packed RGB colour(s) the overlay/dynamic actually painted there across every observing frame; a
  // mismatched pixel is only attributed to one when the canvas's stored value equals a colour recorded for it —
  // otherwise it is a genuine `mismatched` pixel, not contamination from either. A pixel matching both records
  // counts as overlay only (kept in the same field for compatibility with the old "under both" wording).
  const expected = new Uint8Array(bw * bh), overlayColors = new Map<number, Set<number>>(), dynamicColors = new Map<number, Set<number>>();
  const record = (map: Map<number, Set<number>>, wi: number, packed: number) => {
    let set = map.get(wi);
    if (!set) map.set(wi, set = new Set());
    set.add(packed);
  };
  // Ever-clean tracking (docs/ARCHITECTURE.md §七, issue #2): a world pixel this region ever painted is "unobservable" only if
  // it was NEVER, in any frame this canvas actually recorded, both on screen and outside every overlay/dynamic
  // rect at once — i.e. no clean look at it exists anywhere in the recording to heal from. `everVisible` is every
  // such pixel regardless of cleanliness (the analytic denominator: a property of the whole layer/scenario, not
  // just the pixels that ended up contaminated); `everClean` is the subset that had at least one clean look.
  const everVisible = new Set<number>(), everClean = new Set<number>();
  const inRect = (x: number, y: number, rects: { x: number; y: number; width: number; height: number }[]): boolean =>
    rects.some((r) => x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height);
  // What each nested layer of this one showed, per state of its own scroll (its translation less this layer's): canvas
  // position → colour. A parent's canvas may hold its nested layer as it was in one such state.
  const children = scenario.layers.filter((l) => l.parent === layer.id), states = new Map<string, Map<number, number>>();
  // Canvas positions a nested layer showed only as its parent under it would have (`parentUnder`); for a parent,
  // positions under a nested layer where the nested layer showed what the parent has there.
  const alike = new Map<number, Set<number>>();
  const markAlike = (at: number, packed: number) => {
    let values = alike.get(at);
    if (!values) alike.set(at, values = new Set());
    values.add(packed);
  };
  for (const e of entries) {
    const p = layer.path[e.frame],
      v = viewportAt(layer, e.frame),
      pose = layerTranslation(layer, e.frame),
      px = pose.x - originWorld.x,
      py = pose.y - originWorld.y,
      rendered = renderFrame(scenario, e.frame),
      img = rendered.image;
    const dynamicRects = rendered.dynamicRects[layer.id] || [], labels = atlas.labelsAt(e.frame);
    const under = layer.parent ? parentUnder(scenario, layer, e.frame) : undefined;
    for (const child of children) {
      const cv = viewportAt(child, e.frame), own = layerTranslation(child, e.frame), at = layerTranslation(layer, e.frame);
      const ownUnder = parentUnder(scenario, child, e.frame);
      const key = `${child.id}:${own.x - at.x}:${own.y - at.y}`;
      let state = states.get(key);
      if (!state) states.set(key, state = new Map());
      for (let y = cv.y; y < cv.y + cv.height; y++) {
        for (let x = cv.x; x < cv.x + cv.width; x++) {
          if (coveredByLater(scenario, child, e.frame, x, y)) continue;
          const cx = x + px - bx, cy = y + py - by;
          if (cx < 0 || cy < 0 || cx >= bw || cy >= bh) continue;
          const j = (y * img.width + x) * 4, packed = (img.data[j] << 16) | (img.data[j + 1] << 8) | img.data[j + 2];
          state.set(cy * bw + cx, packed);
          if (ownUnder(x, y) === packed) markAlike(cy * bw + cx, packed);
        }
      }
    }
    for (let y = v.y; y < v.y + v.height; y++) {
      for (let x = v.x; x < v.x + v.width; x++) {
        // A nested layer shares its parent's atlas code; it owns its whole viewport. Any layer is only expected where
        // no later layer covers it.
        if ((!layer.parent && labels[y * W + x] !== code) || (nested && coveredByLater(scenario, layer, e.frame, x, y))) {
          continue;
        }
        if (layer.pageEdges) {
          const wx = x - v.x + p.x, wy = y - v.y + p.y;
          if (wx < 0 || wy < 0 || wx >= worldW || wy >= layer.world.height) {
            continue;
          }
        }
        const cx = x + px - bx, cy = y + py - by;
        // Where a nested layer shows what its parent under it would (a blank margin on the same background), which
        // layer drew the pixel cannot be told from the pixels: like `ambiguousPeriod`, it is neither expected here
        // nor invented.
        const j = (y * img.width + x) * 4, shown = (img.data[j] << 16) | (img.data[j + 1] << 8) | img.data[j + 2];
        if (under && under(x, y) === shown) {
          if (cx >= 0 && cy >= 0 && cx < bw && cy < bh) markAlike(cy * bw + cx, shown);
        } else if (cx >= 0 && cy >= 0 && cx < bw && cy < bh) {
          expected[cy * bw + cx] = 1;
        }
        const wi = (y - v.y + p.y) * worldW + (x - v.x + p.x);
        everVisible.add(wi);
        if (!inRect(x, y, rendered.overlayRects) && !inRect(x, y, dynamicRects)) {
          everClean.add(wi);
        }
      }
    }
    for (const r of rendered.overlayRects) {
      for (let y = Math.max(r.y, v.y); y < Math.min(r.y + r.height, v.y + v.height); y++) {
        for (let x = Math.max(r.x, v.x); x < Math.min(r.x + r.width, v.x + v.width); x++) {
          const j = (y * img.width + x) * 4;
          // Only where the overlay actually CHANGED the pixel (see RenderedFrame.beneath). An overlay rect
          // is a bounding box; a mouse pointer paints an arrow inside a 10×16 one and leaves the rest of it
          // showing the page or a page-space dynamic. Recording those untouched colours here made a widget's
          // own animated background count as "screen-overlay contamination" at every world position the
          // pointer's box ever swept across, which is neither what the overlay drew nor what the
          // world-consistency mask is meant to remove.
          if (
            img.data[j] === rendered.beneath[j] && img.data[j + 1] === rendered.beneath[j + 1] &&
            img.data[j + 2] === rendered.beneath[j + 2]
          ) {
            continue;
          }
          record(overlayColors, (y - v.y + p.y) * worldW + (x - v.x + p.x), (img.data[j] << 16) | (img.data[j + 1] << 8) | img.data[j + 2]);
        }
      }
    }
    for (const r of rendered.dynamicRects[layer.id] || []) {
      for (let wy = r.y; wy < r.y + r.height; wy++) {
        for (let wx = r.x; wx < r.x + r.width; wx++) {
          // World → screen for THIS frame: v is the layer's viewport, p its world offset. Not every
          // world pixel of a dynamic's rect is necessarily on screen every frame (a dynamic rect is
          // fixed in world space; the viewport scrolls past it), so out-of-view samples are skipped.
          const sx = v.x + (wx - p.x), sy = v.y + (wy - p.y);
          if (
            sx < v.x || sy < v.y || sx >= v.x + v.width || sy >= v.y + v.height || sx < 0 || sy < 0 || sx >= img.width || sy >= img.height
          ) {
            continue;
          }
          const j = (sy * img.width + sx) * 4;
          record(dynamicColors, wy * worldW + wx, (img.data[j] << 16) | (img.data[j + 1] << 8) | img.data[j + 2]);
        }
      }
    }
  }
  let missing = 0,
    invented = 0,
    mismatched = 0,
    contaminatedOverlay = 0,
    contaminatedDynamic = 0,
    contaminatedOverlayUnobservable = 0,
    contaminatedOverlayRecoverable = 0,
    unobservableProvisional = 0,
    provisional = 0,
    covered = 0,
    expectedCount = 0;
  for (let i = 0; i < expected.length; i++) {
    expectedCount += expected[i];
  }
  const size = result.tileSize, shown: [number, number][] = [];
  // What the canvas holds inside each `atomic` dynamic, per world pixel, to be matched against one frame at a time below.
  const atomic = (layer.dynamics || []).filter((d) => d.atomic), atomicSeen = atomic.map(() => new Map<number, number>());
  for await (const { value: t } of iterate<TileIndex>(store, `tile-index/${canvas.id}/0/`)) {
    const stored = await store.get<StoredTile>(`tile/${canvas.id}/0/${t.x}_${t.y}`);
    if (!stored) {
      throw new Error('Indexed tile is missing.');
    }
    const pixels = await pngTileCodec.decode(stored.blob, size);
    for (let i = 0; i < size * size; i++) {
      if (!(stored.coverage[i >> 3] & (1 << (i & 7)))) {
        continue;
      }
      covered++;
      if ((stored.provisional?.[i >> 3] ?? 0) & (1 << (i & 7))) {
        provisional++;
      }
      const cx = t.x * size + (i % size), cy = t.y * size + Math.floor(i / size), ex = cx - bx, ey = cy - by;
      const isExpected = ex >= 0 && ey >= 0 && ex < bw && ey < bh && expected[ey * bw + ex];
      if (!isExpected) {
        const at = ey * bw + ex;
        if (
          ex >= 0 && ey >= 0 && ex < bw && ey < bh &&
          alike.get(at)?.has((pixels[i * 4] << 16) | (pixels[i * 4 + 1] << 8) | pixels[i * 4 + 2])
        ) {
          continue;
        }
        if (states.size && ex >= 0 && ey >= 0 && ex < bw && ey < bh && [...states.values()].some((s) => s.has(at))) {
          shown.push([at, (pixels[i * 4] << 16) | (pixels[i * 4 + 1] << 8) | pixels[i * 4 + 2]]);
        } else {
          invented++;
        }
        continue;
      }
      expected[ey * bw + ex] = 2;
      const wx = cx + originWorld.x - baseViewport.x, wy = cy + originWorld.y - baseViewport.y;
      const versions = wx >= 0 && wy >= 0 && wx < layer.world.width && wy < layer.world.height
        ? layer.world.versions(wx, wy)
        : [scenario.background];
      const r = pixels[i * 4], g = pixels[i * 4 + 1], bl = pixels[i * 4 + 2];
      atomic.forEach((d, k) => {
        if (wx >= d.rect.x && wy >= d.rect.y && wx < d.rect.x + d.rect.width && wy < d.rect.y + d.rect.height) {
          atomicSeen[k].set((wy - d.rect.y) * d.rect.width + wx - d.rect.x, (r << 16) | (g << 8) | bl);
        }
      });
      const ok = pixels[i * 4 + 3] === 255 &&
        versions.some((c) => Math.abs(c[0] - r) <= tolerance && Math.abs(c[1] - g) <= tolerance && Math.abs(c[2] - bl) <= tolerance);
      if (ok) {
        continue;
      }
      const wi = wy * worldW + wx, packed = (r << 16) | (g << 8) | bl;
      if (overlayColors.get(wi)?.has(packed)) {
        contaminatedOverlay++;
        // Unobservable: this world position was never, in any frame this canvas recorded, both on screen
        // and clear of every overlay/dynamic rect at once — there is no clean observation anywhere in the
        // recording for the world-consistency mask/voting to heal it from, so this is a genuine, permanent
        // limitation of the SOURCE MATERIAL, not a detection gap. Recoverable: the opposite — a clean look
        // existed somewhere, so a pixel still contaminated here is a real miss the engine should fix.
        if (everClean.has(wi)) {
          contaminatedOverlayRecoverable++;
        } else {
          contaminatedOverlayUnobservable++;
          if ((stored.provisional?.[i >> 3] ?? 0) & (1 << (i & 7))) {
            unobservableProvisional++;
          }
        }
      } else if (dynamicColors.get(wi)?.has(packed)) {
        contaminatedDynamic++;
      } else {
        mismatched++;
      }
    }
  }
  for (let i = 0; i < expected.length; i++) {
    if (expected[i] === 1) {
      missing++;
    }
  }
  let moment = 0;
  for (const state of states.values()) {
    moment = Math.max(moment, shown.filter(([at, packed]) => state.get(at) === packed).length);
  }
  // Torn: of the atomic rect's pixels on this canvas, those that disagree with the frame (among this canvas's frames)
  // whose drawing of the rect matches the most of them.
  let torn = 0;
  atomic.forEach((d, k) => {
    const seen = atomicSeen[k];
    if (!seen.size) return;
    let best = 0;
    for (const e of entries) {
      const data = layer.world.at(e.frame), scratch = new World(d.rect.width, d.rect.height);
      for (let y = 0; y < d.rect.height; y++) {
        const from = ((d.rect.y + y) * worldW + d.rect.x) * 4;
        scratch.data.set(data.subarray(from, from + d.rect.width * 4), y * d.rect.width * 4);
      }
      if (!d.every || e.frame % d.every === 0) d.draw(scratch, e.frame, scenario.frames[e.frame].time);
      let agree = 0;
      for (const [i, packed] of seen) {
        if (((scratch.data[i * 4] << 16) | (scratch.data[i * 4 + 1] << 8) | scratch.data[i * 4 + 2]) === packed) agree++;
      }
      best = Math.max(best, agree);
    }
    torn += seen.size - best;
  });
  let analyticUnobservable = 0;
  for (const wi of everVisible) {
    if (!everClean.has(wi)) {
      analyticUnobservable++;
    }
  }
  return {
    errors,
    missing,
    invented,
    mismatched,
    contaminated: contaminatedOverlay + contaminatedDynamic,
    contaminatedOverlay,
    contaminatedDynamic,
    contaminatedOverlayUnobservable,
    contaminatedOverlayRecoverable,
    unobservableProvisional,
    analyticUnobservable,
    torn,
    covered,
    provisional,
    expected: expectedCount,
    moment,
    momentMismatched: shown.length - moment,
    pixelChecked: true,
  };
}
/** [`verifyTruth`]'s counts for one layer's main canvas. */
export interface TruthReport {
  /** Canvas positions some frame placed on the main canvas showed in the layer's true viewport. */
  expected: number;
  covered: number;
  /** Expected but not covered. */
  missing: number;
  /** Of `missing`, pixels at an edge of the page (a world colour that differs from a 4-neighbour's): text, lines,
   *  borders, not the inside of a flat margin. */
  missingContent: number;
  /** Covered where no frame placed on the canvas showed the layer. */
  invented: number;
  /** Covered and expected, with a value that is none of the world's versions of that pixel. */
  wrongValue: number;
}
/** Counts a layer's main canvas against the scenario alone, not the engine's atlas: the expected pixels are the
 *  layer's page as some frame placed on the canvas showed it on screen, in its true viewport (`viewportAt`) and outside
 *  every overlay drawn over it then (a bar, a sheet, a pointer, a bubble), less the pixels a later layer draws over,
 *  the background past the page's edge (`pageEdges`), and, for a nested layer, pixels equal to what its parent shows
 *  under it. `verifyLayer` takes the expected pixels from the atlas, so a region the engine drew too
 *  small (a page margin given to a bar) is not missing there; it is here. The extent is the canvas and every expected
 *  position, not the canvas alone. Placement comes from the truth anchored at the canvas's first placed frame.
 *  Checked against the engine only for layers without nested layers: for a parent and its nested layers the count has
 *  not been compared with anything yet (nested-scroll-box's body shows 35,200 invented, pane-majority's left 301,728),
 *  and those may be the count's own limits rather than the engine's. */
/** A layer's main canvas, the frames placed on it in frame order, and the offset from canvas to truth coordinates that
 *  anchors the truth at the first of them. */
function mainPlacements(result: VerifiableRun, layer: Layer) {
  const region = matchRegion(result, layer), mainId = `${region.id}-part-0`;
  const canvas = result.canvases.find((c) => c.id === mainId);
  if (!canvas) throw new Error(`Main canvas ${mainId} missing.`);
  const placed: { frame: number; x: number; y: number }[] = [];
  for (const o of result.observations) {
    const d = o.decisions.find((x) => x.placement.layer === region.id);
    if (!d || d.placement.skip || d.canvasId !== mainId) continue;
    placed.push({ frame: o.frame, x: d.placement.x, y: d.placement.y });
  }
  placed.sort((a, b) => a.frame - b.frame);
  if (!placed.length) throw new Error(`No frame of ${layer.id} is placed on ${mainId}.`);
  const t0 = layerTranslation(layer, placed[0].frame);
  return { canvas, placed, origin: { x: t0.x - placed[0].x, y: t0.y - placed[0].y } };
}
export async function verifyTruth(
  result: VerifiableRun,
  layer: Layer,
  /** Receives the canvas positions counted as missing, invented and wrong, for a report to locate them. */
  sink?: { missing: [number, number][]; invented: [number, number][]; wrong?: [number, number][] },
): Promise<TruthReport> {
  const { scenario, store } = result, { canvas, placed, origin } = mainPlacements(result, layer);
  const at = (frame: number) => {
    const t = layerTranslation(layer, frame);
    return { x: t.x - origin.x, y: t.y - origin.y };
  };
  let x0 = Math.floor(canvas.bounds.x), y0 = Math.floor(canvas.bounds.y);
  let x1 = Math.ceil(canvas.bounds.x + canvas.bounds.width), y1 = Math.ceil(canvas.bounds.y + canvas.bounds.height);
  for (const p of placed) {
    const v = viewportAt(layer, p.frame), o = at(p.frame);
    x0 = Math.min(x0, v.x + o.x), y0 = Math.min(y0, v.y + o.y);
    x1 = Math.max(x1, v.x + v.width + o.x), y1 = Math.max(y1, v.y + v.height + o.y);
  }
  const bw = x1 - x0, bh = y1 - y0, expected = new Uint8Array(bw * bh), covered = new Uint8Array(bw * bh);
  const world = layer.world;
  for (const p of placed) {
    const v = viewportAt(layer, p.frame), path = layer.path[p.frame], o = at(p.frame), data = world.at(p.frame);
    const under = layer.parent ? parentUnder(scenario, layer, p.frame) : undefined;
    const overlays = renderFrame(scenario, p.frame).overlayRects;
    for (let y = v.y; y < v.y + v.height; y++) {
      for (let x = v.x; x < v.x + v.width; x++) {
        if (coveredByLater(scenario, layer, p.frame, x, y)) continue;
        if (overlays.some((r) => x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)) continue;
        const wx = x - v.x + path.x, wy = y - v.y + path.y;
        const inWorld = wx >= 0 && wy >= 0 && wx < world.width && wy < world.height;
        if (layer.pageEdges && !inWorld) continue;
        if (under && inWorld) {
          const c = world.rgb(data, wx, wy);
          if (under(x, y) === ((c[0] << 16) | (c[1] << 8) | c[2])) continue;
        }
        expected[(y + o.y - y0) * bw + (x + o.x - x0)] = 1;
      }
    }
  }
  const size = result.tileSize;
  let coveredCount = 0, invented = 0, wrongValue = 0;
  for await (const { value: t } of iterate<TileIndex>(store, `tile-index/${canvas.id}/0/`)) {
    const stored = (await store.get<StoredTile>(`tile/${canvas.id}/0/${t.x}_${t.y}`))!;
    const pixels = await pngTileCodec.decode(stored.blob, size);
    for (let i = 0; i < size * size; i++) {
      if (!(stored.coverage[i >> 3] & (1 << (i & 7)))) continue;
      coveredCount++;
      const cx = t.x * size + (i % size), cy = t.y * size + Math.floor(i / size), ex = cx - x0, ey = cy - y0;
      const inside = ex >= 0 && ey >= 0 && ex < bw && ey < bh;
      if (!inside || !expected[ey * bw + ex]) {
        invented++;
        sink?.invented.push([cx, cy]);
        continue;
      }
      covered[ey * bw + ex] = 1;
      const wx = cx + origin.x - layer.viewport.x, wy = cy + origin.y - layer.viewport.y;
      if (wx >= 0 && wy >= 0 && wx < world.width && wy < world.height) {
        const ok = world.versions(wx, wy).some((c) => c[0] === pixels[i * 4] && c[1] === pixels[i * 4 + 1] && c[2] === pixels[i * 4 + 2]);
        if (!ok) wrongValue++, sink?.wrong?.push([cx, cy]);
      }
    }
  }
  let expectedCount = 0, missing = 0, missingContent = 0;
  const flat = (wx: number, wy: number) => {
    const c = world.rgb(world.data, wx, wy);
    return [[1, 0], [-1, 0], [0, 1], [0, -1]].every(([dx, dy]) => {
      const nx = wx + dx, ny = wy + dy;
      if (nx < 0 || ny < 0 || nx >= world.width || ny >= world.height) return true;
      const n = world.rgb(world.data, nx, ny);
      return n[0] === c[0] && n[1] === c[1] && n[2] === c[2];
    });
  };
  for (let i = 0; i < expected.length; i++) {
    if (!expected[i]) continue;
    expectedCount++;
    if (covered[i]) continue;
    missing++;
    sink?.missing.push([(i % bw) + x0, Math.floor(i / bw) + y0]);
    const wx = (i % bw) + x0 + origin.x - layer.viewport.x, wy = Math.floor(i / bw) + y0 + origin.y - layer.viewport.y;
    if (wx >= 0 && wy >= 0 && wx < world.width && wy < world.height && !flat(wx, wy)) missingContent++;
  }
  return { expected: expectedCount, covered: coveredCount, missing, missingContent, invented, wrongValue };
}
/** [`verifyCells`]'s counts for one layer's main canvas. */
export interface CellReport {
  /** Cells some frame placed on the main canvas showed whole: every row of the cell, in order and on consecutive screen
   *  rows of the true viewport, clear of every overlay. */
  cells: number;
  /** Of them, cells the canvas shows pixel for pixel at one vertical offset within `CELL_SEARCH` rows of where the
   *  truth anchored at the canvas's first placed frame puts them. */
  intact: number;
  /** The largest offset among intact cells. */
  maxShift: number;
  /** Covered pixels that are neither the scenario's background nor inside an intact cell's copy: the pieces a torn,
   *  doubled or mixed cell leaves on the canvas. */
  stray: number;
  /** The cells (indices into `layer.cells`) a frame showed whole but the canvas does not show intact. */
  broken: number[];
  /** The cells a frame showed whole of which the canvas shows some row more than once: of the cell's rows, those no
   *  other row of the world repeats in the cell's columns, each found on the canvas, in the columns the truth puts the
   *  cell in, whole and pixel for pixel. A doubled cell can leave one copy intact and the other in pieces, which only
   *  `stray` counts, among every other piece. */
  doubled: number[];
  /** The largest difference between the offsets of two intact cells next to each other in the thread: how far the
   *  canvas moved one cell against the next from where the truth puts them apart. */
  maxGap: number;
}
/** Rows a cell may sit away from its place in the truth: a page that springs is placed by its frames, whose cells
 *  disagree by tens of rows while it moves, so a cell seen only then has no single true position, only a true shape. */
export const CELL_SEARCH = 64;
/** Checks a layer that declares `cells` (a page whose rigid pieces move apart while it scrolls) by shape, not position:
 *  each cell a frame showed whole must appear on the main canvas whole and pixel for pixel, a few rows from its place at
 *  most, and every other covered pixel must be the background. */
export async function verifyCells(result: VerifiableRun, layer: Layer): Promise<CellReport> {
  const cells = layer.cells ?? [], { scenario, store } = result, { canvas, placed, origin } = mainPlacements(result, layer);
  const seen = new Set<number>();
  for (const p of placed) {
    const v = viewportAt(layer, p.frame), path = layer.path[p.frame], overlays = renderFrame(scenario, p.frame).overlayRects;
    const source = (row: number) => path.y + row + (layer.rowOffset ? layer.rowOffset(row, p.frame) : 0);
    cells.forEach((c, i) => {
      if (seen.has(i) || c.x - path.x < 0 || c.x + c.width - path.x > v.width) return;
      let first = -1;
      for (let row = 0; row < v.height && first < 0; row++) if (source(row) === c.y) first = row;
      const rows = Array.from({ length: c.height }, (_, k) => first + k);
      if (first < 0 || first + c.height > v.height || rows.some((r, k) => source(r) !== c.y + k)) return;
      const screen = { x: c.x - path.x + v.x, y: first + v.y, width: c.width, height: c.height };
      const hidden = overlays.some((r) =>
        r.x < screen.x + screen.width && screen.x < r.x + r.width && r.y < screen.y + screen.height && screen.y < r.y + r.height
      );
      if (!hidden) seen.add(i);
    });
  }
  const x0 = Math.floor(canvas.bounds.x), y0 = Math.floor(canvas.bounds.y);
  const bw = Math.ceil(canvas.bounds.x + canvas.bounds.width) - x0, bh = Math.ceil(canvas.bounds.y + canvas.bounds.height) - y0;
  const rgb = new Uint32Array(bw * bh), covered = new Uint8Array(bw * bh), size = result.tileSize;
  for await (const { value: t } of iterate<TileIndex>(store, `tile-index/${canvas.id}/0/`)) {
    const stored = (await store.get<StoredTile>(`tile/${canvas.id}/0/${t.x}_${t.y}`))!;
    const pixels = await pngTileCodec.decode(stored.blob, size);
    for (let i = 0; i < size * size; i++) {
      if (!(stored.coverage[i >> 3] & (1 << (i & 7)))) continue;
      const cx = t.x * size + (i % size) - x0, cy = t.y * size + Math.floor(i / size) - y0;
      if (cx < 0 || cy < 0 || cx >= bw || cy >= bh) continue;
      covered[cy * bw + cx] = 1;
      rgb[cy * bw + cx] = (pixels[i * 4] << 16) | (pixels[i * 4 + 1] << 8) | pixels[i * 4 + 2];
    }
  }
  const world = layer.world, explained = new Uint8Array(bw * bh), broken: number[] = [];
  let intact = 0, maxShift = 0;
  // Intact cells and their offsets.
  const order: [number, number][] = [];
  for (const i of [...seen].sort((a, b) => a - b)) {
    const c = cells[i], cx0 = c.x - origin.x + layer.viewport.x - x0, cy0 = c.y - origin.y + layer.viewport.y - y0;
    const matches = (k: number) => {
      if (cx0 < 0 || cx0 + c.width > bw || cy0 + k < 0 || cy0 + k + c.height > bh) return false;
      for (let y = 0; y < c.height; y++) {
        for (let x = 0; x < c.width; x++) {
          const j = (cy0 + k + y) * bw + cx0 + x, w = world.rgb(world.data, c.x + x, c.y + y);
          if (!covered[j] || rgb[j] !== ((w[0] << 16) | (w[1] << 8) | w[2])) return false;
        }
      }
      return true;
    };
    let shift: number | undefined;
    for (let d = 0; d <= CELL_SEARCH && shift === undefined; d++) {
      if (matches(d)) shift = d;
      else if (d && matches(-d)) shift = -d;
    }
    if (shift === undefined) {
      broken.push(i);
      continue;
    }
    intact++, maxShift = Math.max(maxShift, Math.abs(shift));
    order.push([i, shift]);
    for (let y = 0; y < c.height; y++) explained.fill(1, (cy0 + shift + y) * bw + cx0, (cy0 + shift + y) * bw + cx0 + c.width);
  }
  const bg = (scenario.background[0] << 16) | (scenario.background[1] << 8) | scenario.background[2];
  let stray = 0;
  for (let j = 0; j < rgb.length; j++) if (covered[j] && !explained[j] && rgb[j] !== bg) stray++;
  // Rows of a cell as keys of their pixels in the cell's columns, on the world and on the canvas.
  const key = (pixel: (x: number) => number, width: number) => {
    let a = 2166136261, b = 5381;
    for (let x = 0; x < width; x++) {
      const v = pixel(x);
      a = Math.imul(a ^ v, 16777619) >>> 0, b = (Math.imul(b, 33) + v) >>> 0;
    }
    return `${a}:${b}`;
  };
  const doubled: number[] = [];
  for (const i of [...seen].sort((a, b) => a - b)) {
    const c = cells[i], cx0 = c.x - origin.x + layer.viewport.x - x0;
    if (cx0 < 0 || cx0 + c.width > bw) continue;
    const inWorld = new Map<string, number>(), onCanvas = new Map<string, number>();
    for (let y = 0; y < world.height; y++) {
      const k = key((x) => {
        const w = world.rgb(world.data, c.x + x, y);
        return (w[0] << 16) | (w[1] << 8) | w[2];
      }, c.width);
      inWorld.set(k, (inWorld.get(k) ?? 0) + 1);
    }
    for (let y = 0; y < bh; y++) {
      let whole = true;
      for (let x = 0; x < c.width && whole; x++) whole = covered[y * bw + cx0 + x] === 1;
      if (!whole) continue;
      const k = key((x) => rgb[y * bw + cx0 + x], c.width);
      onCanvas.set(k, (onCanvas.get(k) ?? 0) + 1);
    }
    const twice = Array.from({ length: c.height }, (_, r) =>
      key((x) => {
        const w = world.rgb(world.data, c.x + x, c.y + r);
        return (w[0] << 16) | (w[1] << 8) | w[2];
      }, c.width)).some((k) => inWorld.get(k) === 1 && (onCanvas.get(k) ?? 0) > 1);
    if (twice) doubled.push(i);
  }
  let maxGap = 0;
  order.sort((a, b) => cells[a[0]].y - cells[b[0]].y);
  for (let k = 1; k < order.length; k++) maxGap = Math.max(maxGap, Math.abs(order[k][1] - order[k - 1][1]));
  return { cells: seen.size, intact, maxShift, stray, broken, doubled, maxGap };
}
export async function verifyLayer(result: VerifiableRun, layer: Layer, options: { tolerance?: number } = {}): Promise<LayerReport> {
  const { atlas, scenario } = result, region = matchRegion(result, layer), code = atlas.code(region), tolerance = options.tolerance ?? 0;
  const mainId = `${region.id}-part-0`, mainCanvas = result.canvases.find((c) => c.id === mainId);
  if (!mainCanvas) {
    throw new Error(`Main canvas ${mainId} missing.`);
  }
  // A framed presentation canvas (CanvasMeta.kind === 'presentation') spreads its source fragment's own layer/fragment
  // fields verbatim (see buildFramedCanvas), so without this exclusion it would be double-counted here as a second,
  // ground-truth-less "fragment" of the very layer its source fragment already accounts for.
  const fragments = result.canvases.filter((c) => c.layer === region.id && c.fragment > 0 && c.kind !== 'presentation');
  const W = scenario.width;
  // A single pass over the observation ledger, grouped by each frame's RESOLVED canvas: `decisions[].canvasId` already
  // reflects attachment resolution (render() walks the attachment chain), so frames originally observed on a fragment that
  // was later tied back to another canvas are grouped under that target, exactly where their pixels actually live.
  const canvasFrames = new Map<string, { frame: number; placement: Placement }[]>();
  let framesOnMain = 0, framesOnFragments = 0, skipped = 0;
  for (const o of result.observations) {
    const d = o.decisions.find((x) => x.placement.layer === region.id);
    if (!d) {
      continue;
    }
    if (d.placement.skip) {
      skipped++;
      continue;
    }
    if (d.canvasId === mainId) {
      framesOnMain++;
    } else {
      framesOnFragments++;
    }
    const list = canvasFrames.get(d.canvasId);
    if (list) {
      list.push({ frame: o.frame, placement: d.placement });
    } else {
      canvasFrames.set(d.canvasId, [{ frame: o.frame, placement: d.placement }]);
    }
  }
  let regionPixels = 0;
  for (let y = 0; y < scenario.height; y++) {
    for (let x = 0; x < scenario.width; x++) {
      if (atlas.labels[y * W + x] === code) {
        regionPixels++;
      }
    }
  }
  const main = await verifyCanvas(result, layer, code, mainCanvas, canvasFrames.get(mainId) ?? [], 0, tolerance);
  const fragmentReports: FragmentReport[] = [];
  for (const c of fragments) {
    // An attached fragment (CanvasMeta.attachedTo set) holds no tiles of its own: render() redirected every one of its
    // frames onto the resolved target canvas, so its frames are already counted above under that target's entries.
    if (c.attachedTo) {
      continue;
    }
    const entries = (canvasFrames.get(c.id) ?? []).slice().sort((a, b) => a.frame - b.frame);
    const originFrame = entries.length ? entries[0].frame : 0;
    const check = await verifyCanvas(result, layer, code, c, entries, originFrame, tolerance);
    const finite = check.errors.filter(Number.isFinite);
    fragmentReports.push({
      canvasId: c.id,
      frames: entries.length,
      maxError: finite.length ? Math.max(...finite) : 0,
      missing: check.missing,
      invented: check.invented,
      mismatched: check.mismatched,
      contaminated: check.contaminated,
      contaminatedOverlay: check.contaminatedOverlay,
      contaminatedOverlayUnobservable: check.contaminatedOverlayUnobservable,
      contaminatedOverlayRecoverable: check.contaminatedOverlayRecoverable,
      unobservableProvisional: check.unobservableProvisional,
      analyticUnobservable: check.analyticUnobservable,
      contaminatedDynamic: check.contaminatedDynamic,
      torn: check.torn,
      covered: check.covered,
      pixelChecked: check.pixelChecked,
    });
  }
  const finite = main.errors.filter(Number.isFinite);
  return {
    regionId: region.id,
    mainCanvas,
    fragments,
    framesOnMain,
    framesOnFragments,
    skipped,
    errors: main.errors,
    maxError: finite.length ? Math.max(...finite) : 0,
    meanError: finite.length ? finite.reduce((s, x) => s + x, 0) / finite.length : 0,
    missing: main.missing,
    invented: main.invented,
    mismatched: main.mismatched,
    contaminated: main.contaminated,
    contaminatedOverlay: main.contaminatedOverlay,
    contaminatedOverlayUnobservable: main.contaminatedOverlayUnobservable,
    contaminatedOverlayRecoverable: main.contaminatedOverlayRecoverable,
    unobservableProvisional: main.unobservableProvisional,
    analyticUnobservable: main.analyticUnobservable,
    contaminatedDynamic: main.contaminatedDynamic,
    torn: main.torn,
    covered: main.covered,
    provisional: main.provisional,
    expected: main.expected,
    moment: main.moment,
    momentMismatched: main.momentMismatched,
    regionPixels,
    fragmentReports,
  };
}
/** Static overlays must land in fixed canvases with identical pixels and zero conflicts. A fixed overlay that changes
 *  (`Overlay.settled`) is compared with its settled frame drawn without the dynamic overlays instead. */
export async function verifyFixed(
  result: VerifiableRun,
  rect: { x: number; y: number; width: number; height: number },
  settled?: number,
): Promise<{ canvas: CanvasMeta; mismatched: number; covered: number; conflicts: number }> {
  const { scenario, atlas, store } = result;
  const regions = result.regions.filter((r) => r.kind === 'fixed');
  const first = settled === undefined
    ? renderFrame(scenario, 0).image
    : renderFrame({ ...scenario, overlays: scenario.overlays.filter((o) => o.kind === 'fixed') }, settled).image;
  let mismatched = 0, covered = 0, conflicts = 0, best: CanvasMeta | undefined, bestOverlap = 0;
  for (const region of regions) {
    const canvas = result.canvases.find((c) => c.layer === region.id && c.fragment === 0);
    if (!canvas) {
      continue;
    }
    const overlap = overlapArea(region.rect, rect);
    if (overlap > bestOverlap) {
      bestOverlap = overlap;
      best = canvas;
    }
  }
  if (!best) {
    throw new Error('No fixed canvas overlaps the overlay.');
  }
  const code = atlas.code(result.regions.find((r) => r.id === best!.layer)!), size = result.tileSize;
  for await (const { value: t } of iterate<TileIndex>(store, `tile-index/${best.id}/0/`)) {
    const stored = (await store.get<StoredTile>(`tile/${best.id}/0/${t.x}_${t.y}`))!, pixels = await pngTileCodec.decode(stored.blob, size);
    for (let i = 0; i < size * size; i++) {
      if (!(stored.coverage[i >> 3] & (1 << (i & 7)))) {
        continue;
      }
      const x = t.x * size + (i % size), y = t.y * size + Math.floor(i / size);
      if (
        x < rect.x || y < rect.y || x >= rect.x + rect.width || y >= rect.y + rect.height || atlas.labels[y * scenario.width + x] !== code
      ) {
        continue;
      }
      covered++;
      const j = (y * scenario.width + x) * 4;
      if (pixels[i * 4] !== first.data[j] || pixels[i * 4 + 1] !== first.data[j + 1] || pixels[i * 4 + 2] !== first.data[j + 2]) {
        mismatched++;
      }
    }
    for (const c of stored.conflicts || []) {
      conflicts += c;
    }
  }
  return { canvas: best, mismatched, covered, conflicts };
}
/** Compare a framed print's top or bottom chrome to the chosen observation with dynamic overlays removed.
 *  Map the native rectangle to its edge in each print and count every differing colour. */
export async function verifyFramedChrome(
  result: VerifiableRun,
  rect: { x: number; y: number; width: number; height: number },
): Promise<{ canvases: number; mismatched: number; compared: number }> {
  const { scenario, store } = result, size = result.tileSize;
  const fixedOnly = { ...scenario, overlays: scenario.overlays.filter((o) => o.kind === 'fixed') };
  let canvases = 0, mismatched = 0, compared = 0;
  for (const canvas of result.canvases) {
    const pane = canvas.presentation?.sourceRegion;
    if (canvas.kind !== 'presentation' || !pane) continue;
    const reference = canvas.presentation!;
    const top = rect.y + rect.height <= Math.max(pane.y, reference.bands?.top?.height ?? 0);
    const bottom = rect.y >= Math.min(pane.y + pane.height, scenario.height - (reference.bands?.bottom?.height ?? 0));
    if (!top && !bottom) continue;
    const edge = top ? 'top' : 'bottom';
    const offsetY = top ? 0 : canvas.bounds.height - scenario.height;
    const truth = renderFrame(fixedOnly, reference.bands?.[edge]?.frame ?? reference.referenceFrame).image;
    canvases++;
    for await (const { value: t } of iterate<TileIndex>(store, `tile-index/${canvas.id}/0/`)) {
      const stored = (await store.get<StoredTile>(`tile/${canvas.id}/0/${t.x}_${t.y}`))!,
        pixels = await pngTileCodec.decode(stored.blob, size);
      for (let i = 0; i < size * size; i++) {
        const x = t.x * size + (i % size), y = t.y * size + Math.floor(i / size) - offsetY;
        if (x < rect.x || y < rect.y || x >= Math.min(rect.x + rect.width, pane.x + pane.width) || y >= rect.y + rect.height) {
          continue;
        }
        compared++;
        const j = (y * scenario.width + x) * 4;
        if (pixels[i * 4] !== truth.data[j] || pixels[i * 4 + 1] !== truth.data[j + 1] || pixels[i * 4 + 2] !== truth.data[j + 2]) {
          mismatched++;
        }
      }
    }
  }
  return { canvases, mismatched, compared };
}
/** Reads back a canvas's stored level-0 tiles and checks the coverage bitmap against the canvas's own bookkeeping: the number of
 *  indexed tile rows must equal `CanvasMeta.tileCount`, and the covered-bit count recomputed from every stored tile's coverage
 *  bitmap must equal `CanvasMeta.observedPixels`. This is content-agnostic (it never decodes pixel colour) and applies to any
 *  canvas with tiles — moving, fixed or presentation — so it catches drift between what a canvas believes it holds and what its
 *  tiles actually contain, independent of the per-layer world-truth checks above. It also counts the rows at the top and the
 *  bottom of the canvas's bounds that no tile covers in any column (`blank`): rows the canvas claims that nothing painted,
 *  which a print shows as a transparent band next to its bars. */
export async function verifyCanvasAccounting(
  result: VerifiableRun,
  canvas: CanvasMeta,
): Promise<{
  canvasId: string;
  tileRows: number;
  countedPixels: number;
  tileCountOk: boolean;
  observedPixelsOk: boolean;
  blank: [number, number];
}> {
  const { store } = result, size = result.tileSize, b = canvas.bounds;
  const y0 = Math.floor(b.y), x0 = Math.floor(b.x), x1 = Math.ceil(b.x + b.width);
  const painted = new Uint8Array(Math.max(0, Math.ceil(b.y + b.height) - y0));
  let tileRows = 0, countedPixels = 0;
  for await (const { value: t } of iterate<TileIndex>(store, `tile-index/${canvas.id}/0/`)) {
    tileRows++;
    const stored = await store.get<StoredTile>(`tile/${canvas.id}/0/${t.x}_${t.y}`);
    if (!stored) {
      throw new Error(`Indexed tile ${canvas.id}/0/${t.x}_${t.y} is missing.`);
    }
    countedPixels += countCovered(stored.coverage);
    for (let i = 0; i < size * size; i++) {
      const x = t.x * size + i % size, row = t.y * size + Math.floor(i / size) - y0;
      if (stored.coverage[i >> 3] & (1 << (i & 7)) && x >= x0 && x < x1 && row >= 0 && row < painted.length) painted[row] = 1;
    }
  }
  const top = painted.findIndex((p) => p === 1), bottom = painted.findLastIndex((p) => p === 1);
  return {
    canvasId: canvas.id,
    tileRows,
    countedPixels,
    tileCountOk: tileRows === canvas.tileCount,
    observedPixelsOk: countedPixels === canvas.observedPixels,
    blank: top < 0 ? [painted.length, 0] : [top, painted.length - 1 - bottom],
  };
}
