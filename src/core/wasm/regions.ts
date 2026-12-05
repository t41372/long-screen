/** Region construction and pixel labelling (`src/core/layers.ts::LayerLearner.finish`, `RegionAtlas`), mirroring
 *  `rust/wasm/src/regions.rs`. Three coarse-grained calls, no per-region or per-pixel round trip:
 *  `finishRegions` builds every algorithmic-path region in one call; `manualUncovered` is the one expensive step
 *  of `finish()`'s manual-region branch (the rest is cheap object marshalling `LayerLearner.finish()` keeps
 *  in TS, over data the caller already holds); `labelAtlasResident` builds `RegionAtlas`'s label plane directly
 *  into a NEW core-resident buffer (never copied out and back — the caller owns and frees it) plus the per-code
 *  pixel counts, in one call. */
import type { Rect, Region, RegionEpoch } from '../../types.ts';
import type { Core } from './core.ts';
import type { CoreExports } from './exports.ts';
import { MANUAL_REGION_BYTES, REGION_HEADER_BYTES, REGIONS_FINISH_DESC_BYTES, VOTING_REGION_BYTES } from './exports.ts';
import { writeRegionDescriptor } from './marshal.ts';
import { type ByteReader, ByteWriter } from './bytes.ts';
import { type FrameInput, type Resident, ResidentFrame } from './memory.ts';

export interface FinishAccumulators {
  informativeFrames: number;
  nativeFrames: number;
  rowChange: Float64Array;
  colChange: Float64Array;
  colMoving: Float64Array;
  colMean: Float64Array;
  colGain: Float64Array;
  horizontalGain: Float64Array;
  split: Float64Array;
  evidence: Float64Array;
  activity: Float64Array;
  observations: Float64Array;
  pixelFixed: Float64Array;
  pixelMoving: Float64Array;
  nativeRowChange?: Float64Array;
  nativeColChange?: Float64Array;
}

/** Builds every algorithmic-path region of `finish()` (band detection through the sticky-header cleanup) in one
 *  call. `reference` is the last informative native frame (appearance evidence), when the scan pass kept one. */
export function finishRegions(
  core: Core,
  exports: CoreExports,
  width: number,
  height: number,
  cell: number,
  acc: FinishAccumulators,
  nativeWidth: number,
  nativeHeight: number,
  factor: number,
  reference?: FrameInput,
): Region[] {
  const cols = Math.ceil(width / cell), rows = Math.ceil(height / cell), n = cols * rows;
  const referenceBytes = reference && !(reference instanceof ResidentFrame) ? reference.width * reference.height * 4 : 0;
  const sizes = [
    REGIONS_FINISH_DESC_BYTES,
    height * 8,
    width * 8,
    width * 8,
    cols * 8,
    rows * 8,
    n * 2 * 8,
    n * 2 * 8,
    n * 8,
    n * 8,
    acc.nativeRowChange ? acc.nativeRowChange.length * 8 : 0,
    acc.nativeColChange ? acc.nativeColChange.length * 8 : 0,
    referenceBytes,
    width * 8,
    width * height * 8,
    width * height * 8,
  ];
  const [
    desc,
    rowChangePtr,
    colChangePtr,
    colMeanPtr,
    colGainPtr,
    horizontalGainPtr,
    splitPtr,
    evidencePtr,
    activityPtr,
    observationsPtr,
    nativeRowChangePtr,
    nativeColChangePtr,
    referenceScratch,
    colMovingPtr,
    pixelFixedPtr,
    pixelMovingPtr,
  ] = core.scratch(sizes);
  core.writeBytes(rowChangePtr, acc.rowChange);
  core.writeBytes(colChangePtr, acc.colChange);
  core.writeBytes(colMovingPtr, acc.colMoving);
  core.writeBytes(colMeanPtr, acc.colMean);
  core.writeBytes(colGainPtr, acc.colGain);
  core.writeBytes(horizontalGainPtr, acc.horizontalGain);
  core.writeBytes(splitPtr, acc.split);
  core.writeBytes(evidencePtr, acc.evidence);
  core.writeBytes(activityPtr, acc.activity);
  core.writeBytes(observationsPtr, acc.observations);
  core.writeBytes(pixelFixedPtr, acc.pixelFixed);
  core.writeBytes(pixelMovingPtr, acc.pixelMoving);
  if (acc.nativeRowChange) core.writeBytes(nativeRowChangePtr, acc.nativeRowChange);
  if (acc.nativeColChange) core.writeBytes(nativeColChangePtr, acc.nativeColChange);
  const referencePtr = reference ? core.placeFrame(reference, referenceScratch) : 0;
  const view = new DataView(exports.memory.buffer, desc, REGIONS_FINISH_DESC_BYTES);
  view.setUint32(0, width, true);
  view.setUint32(4, height, true);
  view.setUint32(8, cell, true);
  view.setFloat64(16, acc.informativeFrames, true);
  view.setFloat64(24, acc.nativeFrames, true);
  view.setUint32(32, rowChangePtr, true);
  view.setUint32(36, colChangePtr, true);
  view.setUint32(40, colMeanPtr, true);
  view.setUint32(44, colGainPtr, true);
  view.setUint32(48, horizontalGainPtr, true);
  view.setUint32(52, splitPtr, true);
  view.setUint32(56, evidencePtr, true);
  view.setUint32(60, activityPtr, true);
  view.setUint32(64, observationsPtr, true);
  view.setUint32(68, acc.nativeRowChange ? nativeRowChangePtr : 0, true);
  view.setUint32(72, acc.nativeColChange ? nativeColChangePtr : 0, true);
  view.setUint32(76, referencePtr, true);
  view.setUint32(80, reference ? reference.width : 0, true);
  view.setUint32(84, reference ? reference.height : 0, true);
  view.setFloat64(88, nativeWidth, true);
  view.setFloat64(96, nativeHeight, true);
  view.setUint32(104, factor, true);
  view.setUint32(108, colMovingPtr, true);
  view.setUint32(112, pixelFixedPtr, true);
  view.setUint32(116, pixelMovingPtr, true);
  return readRegions(core, exports, core.check(exports.ls_regions_finish(desc), 'regions finish'), width, height, factor);
}

/** Drains (and frees) a regions handle holding automatically built regions (`ls_regions_finish`, or the regions a
 *  scan session or learner finished with), as `Region` objects in the persisted row's shape. `width`/`height` are
 *  the analysis size the masks were built at. */
function readRegions(core: Core, exports: CoreExports, handle: number, width: number, height: number, factor: number): Region[] {
  try {
    const count = core.check(exports.ls_regions_count(handle), 'regions count');
    const cellsTotal = core.check(exports.ls_regions_cells_total(handle), 'regions cells total');
    // Safe to re-plan the arena here (aliasing the descriptor/accumulator buffers above): `ls_regions_finish`
    // already copied everything it read into the handle's own `Vec<RegionOut>`, so nothing still borrows them.
    // `labelAtlas` below must NOT do this — see its comment.
    const [headersPtr, masksPtr, cellsPtr] = core.scratch([count * REGION_HEADER_BYTES, count * width * height, cellsTotal * 4]);
    core.check(exports.ls_regions_read_headers(handle, headersPtr), 'regions read headers');
    core.check(exports.ls_regions_read_masks(handle, masksPtr), 'regions read masks');
    core.check(exports.ls_regions_read_cells(handle, cellsPtr), 'regions read cells');
    const headers = new DataView(exports.memory.buffer, headersPtr, count * REGION_HEADER_BYTES);
    const masks = new Uint8Array(exports.memory.buffer, masksPtr, count * width * height);
    // `core.readBytes()`, not `exports.memory.buffer.slice()`: on the threads build `memory.buffer` is a
    // `SharedArrayBuffer`, and `ArrayBuffer.prototype.slice`/`SharedArrayBuffer.prototype.slice` return the same
    // buffer type as their receiver — a "copy" of a `SharedArrayBuffer` is still shared. `readBytes` instead
    // slices the `Uint8Array` *view*, and `TypedArray.prototype.slice` always allocates a plain `ArrayBuffer`
    // regardless of the source, giving a genuine copy that is safe to hand to `structuredClone`/`postMessage`/
    // IndexedDB later (see regions-parity.test.ts's shared-memory guard test).
    const cellsBytes = core.readBytes(cellsPtr, cellsTotal * 4);
    const cellIndices = new Uint32Array(cellsBytes.buffer, cellsBytes.byteOffset, cellsTotal);
    const readRect = (at: number): Rect => ({
      x: headers.getFloat64(at, true),
      y: headers.getFloat64(at + 8, true),
      width: headers.getFloat64(at + 16, true),
      height: headers.getFloat64(at + 24, true),
    });
    const out: Region[] = [];
    let cellsAt = 0;
    for (let i = 0; i < count; i++) {
      const o = i * REGION_HEADER_BYTES;
      const kind = headers.getUint32(o, true) === 1 ? 'fixed' : 'moving';
      const idIndex = headers.getUint32(o + 4, true);
      const bandSide = headers.getUint32(o + 8, true);
      const hasCells = headers.getUint32(o + 12, true) !== 0;
      const cellsCount = headers.getUint32(o + 16, true);
      const rect = readRect(o + 20);
      const crop = readRect(o + 52);
      const solid = headers.getUint32(o + 84, true) !== 0;
      const mask = masks.slice(i * width * height, (i + 1) * width * height);
      const cells = hasCells ? Array.from(cellIndices.subarray(cellsAt, cellsAt + cellsCount)) : undefined;
      cellsAt += cellsCount;
      // Object shape (key order) matches the frozen TS oracle exactly: it is part of the persisted row (F2 —
      // `this.store.put('regions', ...)` hashes key insertion order), not just data.
      let region: Region;
      if (!hasCells) {
        // The pane divider: `finish()` never gave it a `cells` array.
        region = { id: `layer-${idIndex}`, name: '固定分隔界面', kind: 'fixed', rect, mask, maskWidth: width, maskHeight: height, factor };
      } else if (cellsCount === 0) {
        // A band-expansion-created fixed region: `cells: []` at construction, never appended to.
        region = {
          id: `layer-${idIndex}`,
          name: '固定界面',
          kind: 'fixed',
          rect,
          mask,
          maskWidth: width,
          maskHeight: height,
          cells: [],
          factor,
        } as Region;
      } else {
        region = {
          id: `layer-${idIndex}`,
          name: kind === 'fixed' ? '固定界面' : `内容画布 ${idIndex + 1}`,
          kind,
          cells,
          rect,
          mask,
          maskWidth: width,
          maskHeight: height,
          factor,
        } as Region;
      }
      if (bandSide > 0) (region as Region & { bandSide?: number }).bandSide = bandSide;
      region.crop = crop;
      region.solid = solid;
      out.push(region);
    }
    return out;
  } finally {
    exports.ls_regions_free(handle);
  }
}

/** Name of the region that owns the native pixels a hand-placed layout leaves uncovered
 *  (`rust/long-screen/src/engine/layers.rs::UNASSIGNED_NAME`); region names are a fixed zh vocabulary. */
const UNASSIGNED_NAME = '未指定区域 · 屏幕坐标观察';

/** Decodes a finished region set (`rust/wasm/src/regions.rs::write_finished`) at `r`'s position. An automatic
 *  layout is read from its regions handle; a hand-placed one keeps the caller's own `manual` region objects (their
 *  keys are the settings' own, `epochs` included) and adds what the engine decided: ids, exclusions and the
 *  unassigned region. An automatic region whose ownership changes during the run carries the engine's `epochs`. */
export function readFinished(
  core: Core,
  exports: CoreExports,
  r: ByteReader,
  width: number,
  height: number,
  factor: number,
  manual: Region[],
): Region[] {
  const count = r.u32(), decided: { unassigned: boolean; exclusions: Rect[]; epochs: RegionEpoch[]; sticky: Rect[]; until: number }[] = [];
  const rects = (): Rect[] => {
    const out: Rect[] = [];
    for (let n = r.u32(), k = 0; k < n; k++) out.push({ x: r.f64(), y: r.f64(), width: r.f64(), height: r.f64() });
    return out;
  };
  for (let i = 0; i < count; i++) {
    r.u32();
    const unassigned = r.u32() === 1, exclusions = rects(), epochs: RegionEpoch[] = [];
    for (let n = r.u32(), k = 0; k < n; k++) epochs.push({ from: r.u32(), exclusions: rects() });
    // `until` travels as frame + 1, with 0 for none.
    decided.push({ unassigned, exclusions, epochs, sticky: rects(), until: r.u32() });
  }
  const handle = r.u32();
  if (!manual.length) {
    const regions = readRegions(core, exports, handle, width, height, factor);
    // Epochs, candidate sticky blocks and then `until` go last, as the native `regions` row writes them
    // (rust/long-screen/src/scan.rs).
    regions.forEach((region, i) => {
      if (decided[i]?.epochs.length) region.epochs = decided[i].epochs;
      if (decided[i]?.sticky.length) region.sticky = decided[i].sticky;
      if (decided[i]?.until) region.until = decided[i].until - 1;
    });
    return regions;
  }
  try {
    const [headersPtr] = core.scratch([count * REGION_HEADER_BYTES]);
    core.check(exports.ls_regions_read_headers(handle, headersPtr), 'regions read headers');
    const headers = new DataView(core.readBytes(headersPtr, count * REGION_HEADER_BYTES).buffer);
    const out: Region[] = manual.map((region, i) => ({
      ...region,
      id: `layer-${i}`,
      manual: true,
      maskWidth: width,
      maskHeight: height,
      factor,
      exclusions: decided[i].exclusions,
    }));
    for (let i = manual.length; i < count; i++) {
      const at = i * REGION_HEADER_BYTES + 20;
      out.push({
        id: `layer-${i}`,
        name: UNASSIGNED_NAME,
        kind: 'fixed',
        rect: {
          x: headers.getFloat64(at, true),
          y: headers.getFloat64(at + 8, true),
          width: headers.getFloat64(at + 16, true),
          height: headers.getFloat64(at + 24, true),
        },
        manual: true,
        unassigned: decided[i].unassigned,
        maskWidth: width,
        maskHeight: height,
        factor,
        exclusions: decided[i].exclusions,
      });
    }
    return out;
  } finally {
    exports.ls_regions_free(handle);
  }
}

/** Hand-placed regions as `ls_scan_finish`/`ls_learner_finish` read them (`MANUAL_REGION_BYTES` each); returns
 *  the pointer (0 for none). Plans its own scratch, so call it right before the export that reads it. */
export function writeManual(core: Core, exports: CoreExports, manual: Region[]): number {
  if (!manual.length) return 0;
  const [ptr] = core.scratch([manual.length * MANUAL_REGION_BYTES]);
  const view = new DataView(exports.memory.buffer, ptr, manual.length * MANUAL_REGION_BYTES);
  manual.forEach((region, i) => {
    core.writeRect(ptr + i * MANUAL_REGION_BYTES, region.rect);
    view.setUint32(i * MANUAL_REGION_BYTES + 32, region.kind === 'moving' ? 0 : region.kind === 'fixed' ? 1 : 2, true);
    view.setUint32(i * MANUAL_REGION_BYTES + 36, 0, true);
  });
  return ptr;
}

const STATUS_TOO_MANY_REGIONS = -2;

/** `RegionAtlas`'s pixel labelling for `regions`, written directly into a NEW core-resident label plane (never a
 *  scratch buffer copied back out to JS — the hot compositing path reads it from core memory, see solve.ts/
 *  render.ts/compositor.ts), plus the per-code pixel counts computed in the same Rust call. Reuses the 64-byte
 *  per-region wire format `ls_voting_new` defines (rect, exclusions, crop, solid, mask). Caller owns the
 *  returned `resident` and must free it exactly once (`RegionAtlas.dispose()` / `run()`'s finally). */
export function labelAtlasResident(
  core: Core,
  exports: CoreExports,
  regions: Region[],
  width: number,
  height: number,
  frame = 0,
): { resident: Resident; counts: Uint32Array } {
  if (regions.length > 254) {
    // Matches the error `RegionAtlas`'s former all-TS constructor threw; the Rust side rejects the same limit
    // with `STATUS_TOO_MANY_REGIONS`, checked below too in case a caller bypasses this early return.
    throw new Error('Too many regions for the pixel atlas.');
  }
  // The label plane is a PERSISTENT allocation (core.alloc, freed by the caller later), not part of the
  // transient scratch arena: it must survive this call. Every transient buffer (region descriptors and the
  // small counts output) is planned in ONE scratch() call: the arena is a bump allocator that resets to its
  // start on each plan(), so a second call would silently alias — or, once large enough to regrow, invalidate —
  // the pointers this one already handed out.
  const resident = core.alloc(width * height);
  try {
    const epochs = epochBytes(regions);
    const sizes: number[] = [regions.length * VOTING_REGION_BYTES];
    for (const r of regions) {
      sizes.push((r.exclusions?.length || 0) * 32, r.crop ? 32 : 0, r.mask && !r.solid ? r.mask.byteLength : 0);
    }
    sizes.push((regions.length + 1) * 4, epochs?.length ?? 0);
    const ptr = core.scratch(sizes), base = ptr[0], countsPtr = ptr[ptr.length - 2], epochsPtr = ptr[ptr.length - 1];
    regions.forEach((r, i) => {
      const [exclusions, crop, mask] = ptr.slice(1 + i * 3, 4 + i * 3);
      writeRegionDescriptor(exports, base, i * VOTING_REGION_BYTES, r, exclusions, crop, mask);
    });
    if (epochs) core.writeBytes(epochsPtr, epochs);
    const status = exports.ls_regions_label_atlas(
      base,
      regions.length,
      width,
      height,
      epochs ? epochsPtr : 0,
      epochs?.length ?? 0,
      frame,
      resident.ptr,
      countsPtr,
    );
    if (status === STATUS_TOO_MANY_REGIONS) throw new Error('Too many regions for the pixel atlas.');
    core.check(status, 'regions label atlas');
    // See the shared-memory note on the identical pattern in `finishRegions` above: `readBytes` (a
    // `Uint8Array.slice()`), not `exports.memory.buffer.slice()`, so `counts` is a plain copy even on the
    // threads build's `SharedArrayBuffer`-backed memory. `RegionAtlas.counts` (src/core/layers.ts) lives for
    // the whole run, so a shared view here would silently outlive the call it came from.
    const countsBytes = core.readBytes(countsPtr, (regions.length + 1) * 4);
    const counts = new Uint32Array(countsBytes.buffer, countsBytes.byteOffset, regions.length + 1);
    return { resident, counts };
  } catch (error) {
    resident.free();
    throw error;
  }
}

/** The regions' ownership epochs in `rust/wasm/src/regions.rs::read_epochs`'s format, or undefined when none has any. */
function epochBytes(regions: Region[]): Uint8Array | undefined {
  if (!regions.some((r) => r.epochs?.length)) return undefined;
  const w = new ByteWriter();
  for (const r of regions) {
    w.u32(r.epochs?.length ?? 0);
    for (const e of r.epochs ?? []) {
      w.u32(e.from).u32(e.exclusions.length);
      for (const x of e.exclusions) w.f64(x.x).f64(x.y).f64(x.width).f64(x.height);
    }
  }
  return w.toBytes();
}

/** The frames at which the regions' ownership may change, ascending, starting with 0
 *  (`rust/long-screen/src/kernels/regions/epochs.rs::epoch_starts`). */
export function epochStarts(core: Core, exports: CoreExports, regions: Region[]): number[] {
  const epochs = epochBytes(regions);
  if (!epochs) return [0];
  const capacity = 1 + regions.reduce((n, r) => n + (r.epochs?.length ?? 0), 0);
  const [epochsPtr, out] = core.scratch([epochs.length, capacity * 4]);
  core.writeBytes(epochsPtr, epochs);
  const n = exports.ls_regions_epoch_starts(epochsPtr, epochs.length, regions.length, out, capacity);
  core.check(n, 'regions epoch starts');
  const bytes = core.readBytes(out, n * 4);
  return [...new Uint32Array(bytes.buffer, bytes.byteOffset, n)];
}

/** Which of `starts` frame `frame` falls in (`epochs.rs::epoch_index`). */
export function epochIndex(core: Core, exports: CoreExports, starts: number[], frame: number): number {
  if (starts.length === 1) return 0;
  const [ptr] = core.scratch([starts.length * 4]);
  core.writeBytes(ptr, new Uint8Array(new Uint32Array(starts).buffer));
  const index = exports.ls_regions_epoch_index(ptr, starts.length, frame);
  core.check(index, 'regions epoch index');
  return index;
}
