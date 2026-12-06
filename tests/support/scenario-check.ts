import { TileStore } from '../../src/storage/tiles.ts';
import { rasterRows } from '../../src/export/png.ts';
import { assert, assertEquals } from '@std/assert';
import { fromFileUrl } from '@std/path';
import { buildScenario, SCENARIO_NAMES } from '../../src/synthetic/scenarios.ts';
import { renderFrame, type Scenario } from '../../src/synthetic/world.ts';
import type { Settings } from '../../src/types.ts';
/** Every scenario checkScenario() can run: the named catalogue plus the one extra fixture-file-backed scenario
 *  ('fixture', not in SCENARIO_NAMES). registerShard() below derives each shard from this single list, so it and
 *  scripts/fingerprint-scenarios.ts always traverse exactly the same set in the same order. */
export const SCENARIO_CATALOGUE: readonly string[] = [...SCENARIO_NAMES, 'fixture'];
import { type CellReport, type FragmentReport, type TruthReport, verifyCells, verifyTruth } from '../../src/synthetic/verify.ts';
import { type RunResult, runScenario, verifyCanvasAccounting, verifyFixed, verifyFramedChrome, verifyLayer } from './run.ts';
export interface ScenarioReport {
  name: string;
  seconds: number;
  frames: number;
  status: string;
  /** Integer analysis downscale factor the engine computed for this scenario's frame size and settings. */
  factor: number;
  layers: Record<
    string,
    {
      maxError: number;
      missing: number;
      invented: number;
      mismatched: number;
      contaminated: number;
      contaminatedOverlay: number;
      contaminatedOverlayUnobservable: number;
      contaminatedOverlayRecoverable: number;
      unobservableProvisional: number;
      analyticUnobservable: number;
      contaminatedDynamic: number;
      torn: number;
      provisionalPixels: number;
      renderProvisionalPixels: number;
      skipped: number;
      fragments: number;
      covered: number;
      fragmentReports: FragmentReport[];
      /** `verifyTruth`: the main canvas against the scenario alone, not the engine's atlas. */
      truth: TruthReport;
      /** `verifyCells`, for a layer that declares `cells`. */
      cells?: CellReport;
    }
  >;
  fixed: Record<string, { mismatched: number; conflicts: number; covered: number; learned?: false }>;
  codes: string[];
  memory: RunResult['memory'];
}
/** What `verifyTruth` finds beyond a scenario's `maxMissing`/`maxInvented` today, per layer: ratchets, measured on
 *  2026-11-30 (test-results/quality-1127/r3/r11/), that only move down. `verifyLayer` takes its expected pixels from the
 *  engine's atlas, so a region drawn smaller than the page loses nothing to it; these pixels are page a frame showed
 *  outside every overlay that the main canvas does not hold (missing), or canvas pixels no frame showed there
 *  (invented).
 *  - The page's last 96 rows, seen only in the strip below or around a floating glass bar, which the bar's band owns
 *    (test-results/quality-1127/BAND-OWNERSHIP.md): the five glass-footer scenarios.
 *  - Page the canvas holds where an overlay sat in every frame, which `verifyLayer` reports as contamination:
 *    chrome-everything (a 52 × 32 block), phone and thumb-beside-* (a 4–6 px column at the scrollbar).
 *  - Not explained yet, follow-ups: a 20 px column at an edge the whole page down, which the learner gives to a fixed
 *    strip (toolbar-collapse and toolbar-returns at the left edge, glass-tab-bar at both, panes at each pane's inner
 *    edge); map-pan-chips and
 *    map-sheet-corners (areas of the map); header-lag-collapse (44 rows above the page); phone and thumb-beside-margin
 *    (a corner near the bottom right); spring-thread-flick, spring-thread-flick-moving and spring-thread-drag (3, 3 and 8 whole rows' worth, measured
 *    with the poses that drift through the spring: docs/ARCHITECTURE.md §七 "弹簧滞后"); spring-thread-carry invents 72
 *    whole rows past the page's end, where its final rest is placed by a pose 72 rows off; spring-thread-turn misses 51
 *    whole rows at its top, which the frame furthest back shows only with its top cell lagging 38 rows, under a pose 13
 *    rows off, and no other frame shows, and 9 at the page's end. */
export const TRUTH_RATCHETS: Record<string, Record<string, { missing?: number; invented?: number }>> = {
  'panes': { left: { missing: 13600 }, right: { missing: 15560 } },
  'phone': { body: { missing: 7153, invented: 538 } },
  'toolbar-collapse': { body: { missing: 35040 } },
  'toolbar-returns': { body: { missing: 29040 } },
  'chrome-everything': { body: { invented: 1664 } },
  'glass-tab-bar': { body: { missing: 135952 } },
  'map-pan-chips': { body: { missing: 120887 } },
  'header-lag-collapse': { body: { invented: 17160 } },
  'thumb-beside-page': { body: { invented: 264 } },
  'thumb-beside-margin': { body: { missing: 8188, invented: 132 } },
  'map-sheet-corners': { body: { missing: 15788 } },
  'springy-glass-thread': { answer: { missing: 25332 } },
  'inset-glass-footer': { answer: { missing: 30912 } },
  'narrow-glass-capsule': { answer: { missing: 34304 } },
  'bounced-glass-footer': { answer: { missing: 30912 } },
  'settled-glass-thread': { answer: { missing: 36864 } },
  'spring-thread-flick': { body: { missing: 1620 } },
  'spring-thread-drag': { body: { missing: 4320 } },
  'spring-thread-flick-moving': { body: { missing: 1620 } },
  'spring-thread-carry': { body: { invented: 38880 } },
  'spring-thread-turn': { body: { missing: 32400 } },
};
/** Rows at the top or bottom of a canvas's bounds that no tile covers (`verifyCanvasAccounting`'s `blank`), where they
 *  are known today: ratchets, measured on 2026-12-03, that only move down. The page region's rect starts at row 18, but
 *  its first ownership epoch leaves rows 18–96 to the bar, and the page canvas's top is the first frame: its first 78
 *  rows are never painted. The fixed strip the learner gives the 20 px column at the left edge (`TRUTH_RATCHETS`)
 *  starts at row 18 too, under the bar in every frame: its first 30. The framed print covers both with the bar's band.
 *  A follow-up. */
export const BLANK_EDGE_RATCHETS: Record<string, Record<string, number>> = {
  'toolbar-collapse': { 'layer-0-part-0': 78, 'layer-2-part-0': 30 },
  'light-toolbar-collapse': { 'layer-0-part-0': 78 },
  'toolbar-returns': { 'layer-0-part-0': 78, 'layer-2-part-0': 30 },
};
/** Runs a named scenario through the real engine and asserts its ground-truth invariants. */
export async function checkScenario(name: string, settings: Partial<Settings> = {}): Promise<ScenarioReport> {
  const scenario = buildScenario(name), result = await runScenario(scenario, { ...scenario.settings, ...settings });
  try {
    return await checkResult(name, scenario, result);
  } finally {
    // result.atlas (src/core/layers.ts's RegionAtlas) owns a core-resident buffer that nothing else frees.
    result.dispose();
  }
}
async function checkResult(name: string, scenario: Scenario, result: RunResult): Promise<ScenarioReport> {
  const e = scenario.expect;
  assertEquals(result.project.status, e.status, `${name}: status ${result.project.status} (${result.project.error ?? ''})`);
  if (e.frames !== undefined) {
    assertEquals(result.project.renderedFrames, e.frames, `${name}: rendered frames`);
  } else {
    assertEquals(result.project.renderedFrames, scenario.frames.length, `${name}: every frame rendered`);
  }
  assertEquals(result.observations.length, result.project.renderedFrames, `${name}: one observation ledger row per frame`);
  for (const code of e.diagnostics.present) {
    assert(result.codes.has(code), `${name}: expected diagnostic ${code}; got ${[...result.codes].join(',')}`);
  }
  for (const code of e.diagnostics.absent) {
    assert(!result.codes.has(code), `${name}: unexpected diagnostic ${code}`);
  }
  assert(result.memory.peakResidentTiles <= result.memory.tileCacheLimit, `${name}: tile cache exceeded`);
  if (e.factor !== undefined) {
    assertEquals(result.engine.factor, e.factor, `${name}: analysis factor`);
  }
  if (e.framedEnding) {
    const { frame, pageTop, marker } = e.framedEnding;
    const print = result.canvases.find((c) => c.kind === 'presentation' && c.fragment === 0)!;
    assert(print, 'missing framed ending');
    const truth = renderFrame(scenario, frame).image;
    assertEquals(print.bounds.width, truth.width);
    const start = print.bounds.height - truth.height;
    const tiles = new TileStore(result.store, result.tileSize);
    let y = 0, wrong = 0, copies = 0, expected = 0;
    try {
      for await (const row of rasterRows(tiles, print.id, print.bounds)) {
        for (let x = 0; x < truth.width; x++) {
          const at = x * 4;
          if (row[at] === marker[0] && row[at + 1] === marker[1] && row[at + 2] === marker[2]) copies++;
          if (y < start + pageTop) continue;
          const i = ((y - start) * truth.width + x) * 4;
          if (truth.data[i] === marker[0] && truth.data[i + 1] === marker[1] && truth.data[i + 2] === marker[2]) expected++;
          if (
            row[at] !== truth.data[i] || row[at + 1] !== truth.data[i + 1] || row[at + 2] !== truth.data[i + 2] ||
            row[at + 3] !== truth.data[i + 3]
          ) wrong++;
        }
        y++;
      }
    } finally {
      tiles.free();
    }
    assert(expected > 0);
    assertEquals(copies, expected, `${name}: one copy of the marker`);
    assert(wrong <= (e.framedEnding.maxWrong ?? 0), `${name}: ${wrong} pixels of the settled page and bar differ`);
    assertEquals(print.bounds.height, e.framedEnding.height, 'the upstream page is retained and the overshoot is absent');
  }
  for (const band of e.framedBands ?? []) {
    const print = result.canvases.find((c) => c.kind === 'presentation' && c.fragment === 0);
    assert(print, `${name}: missing framed print`);
    assertEquals(print.bounds.width, scenario.width);
    const truth = renderFrame(scenario, band.frame).image;
    const bottom = band.edge === 'bottom';
    const rect = { x: 0, y: bottom ? print.bounds.height - band.height : 0, width: scenario.width, height: band.height };
    let sourceY = bottom ? scenario.height - band.height : 0, holes = 0, mismatched = 0;
    const tiles = new TileStore(result.store, result.tileSize);
    try {
      for await (const row of rasterRows(tiles, print.id, rect)) {
        const start = sourceY++ * scenario.width * 4;
        for (let i = 0; i < row.length; i += 4) {
          if (!row[i + 3]) holes++;
          if (
            row[i] !== truth.data[start + i] || row[i + 1] !== truth.data[start + i + 1] ||
            row[i + 2] !== truth.data[start + i + 2] || row[i + 3] !== truth.data[start + i + 3]
          ) mismatched++;
        }
      }
    } finally {
      tiles.free();
    }
    assertEquals(sourceY, bottom ? scenario.height : band.height, `${name}: every declared band row was compared`);
    assertEquals({ holes, mismatched }, { holes: 0, mismatched: 0 }, `${name}: framed ${band.edge} vs source frame ${band.frame}`);
    assertEquals(
      print.presentation?.bands?.[band.edge],
      { frame: band.frame, height: band.height },
      `${name}: native ${band.edge} band extent and moment`,
    );
  }
  // Content-agnostic bookkeeping check: every canvas with tiles must have a level-0 tile-index whose row count matches
  // its own tileCount, and whose recomputed covered-bit total matches its own observedPixels. Covers moving, fixed and
  // presentation canvases alike, independent of the per-layer world-truth checks below.
  for (const canvas of result.canvases) {
    if (!canvas.tileCount) {
      continue;
    }
    const a = await verifyCanvasAccounting(result, canvas);
    assertEquals(a.tileRows, canvas.tileCount, `${name}/${canvas.id}: tile-index row count ${a.tileRows} vs tileCount ${canvas.tileCount}`);
    assertEquals(
      a.countedPixels,
      canvas.observedPixels,
      `${name}/${canvas.id}: recomputed covered pixels ${a.countedPixels} vs observedPixels ${canvas.observedPixels}`,
    );
    const allowed = BLANK_EDGE_RATCHETS[name]?.[canvas.id] ?? 0;
    assert(
      Math.max(...a.blank) <= allowed,
      `${name}/${canvas.id}: ${a.blank[0]} rows at the top and ${a.blank[1]} at the bottom of the canvas's bounds that nothing painted`,
    );
  }
  const report: ScenarioReport = {
    name,
    seconds: Number(result.seconds.toFixed(1)),
    frames: result.project.renderedFrames,
    status: result.project.status,
    factor: result.engine.factor,
    layers: {},
    fixed: {},
    codes: [...result.codes],
    memory: result.memory,
  };
  for (const layer of scenario.layers) {
    const v = await verifyLayer(result, layer), expectedFragments = e.fragments[layer.id];
    const truth = await verifyTruth(result, layer), ratchet = TRUTH_RATCHETS[name]?.[layer.id] ?? {};
    assert(
      truth.missing <= (ratchet.missing ?? e.maxMissing ?? 0),
      `${name}/${layer.id}: ${truth.missing} pixels of page a frame showed are missing from the canvas (verifyTruth)`,
    );
    assert(
      truth.invented <= (ratchet.invented ?? e.maxInvented ?? 0),
      `${name}/${layer.id}: ${truth.invented} canvas pixels no frame showed there (verifyTruth)`,
    );
    report.layers[layer.id] = {
      maxError: v.maxError,
      missing: v.missing,
      invented: v.invented,
      mismatched: v.mismatched,
      contaminated: v.contaminated,
      contaminatedOverlay: v.contaminatedOverlay,
      contaminatedOverlayUnobservable: v.contaminatedOverlayUnobservable,
      contaminatedOverlayRecoverable: v.contaminatedOverlayRecoverable,
      unobservableProvisional: v.unobservableProvisional,
      analyticUnobservable: v.analyticUnobservable,
      contaminatedDynamic: v.contaminatedDynamic,
      torn: v.torn,
      provisionalPixels: v.provisional,
      renderProvisionalPixels: v.mainCanvas.provisionalPixels,
      skipped: v.skipped,
      fragments: v.fragments.length,
      covered: v.covered,
      fragmentReports: v.fragmentReports,
      truth,
    };
    if (layer.cells) {
      const cells = await verifyCells(result, layer);
      report.layers[layer.id].cells = cells;
      assert(
        cells.cells - cells.intact <= (e.maxBrokenCells ?? 0),
        `${name}/${layer.id}: ${cells.cells - cells.intact} of ${cells.cells} cells are not whole on the canvas (${cells.broken})`,
      );
      assert(cells.stray <= (e.maxStray ?? 0), `${name}/${layer.id}: ${cells.stray} stray pixels outside whole cells`);
      assert(
        cells.doubled.length <= (e.maxDoubledCells ?? 0),
        `${name}/${layer.id}: ${cells.doubled.length} cells shown twice (${cells.doubled})`,
      );
      assert(cells.maxGap <= (e.maxCellGap ?? 0), `${name}/${layer.id}: neighbouring cells ${cells.maxGap} rows apart from the truth`);
    }
    if (e.bounds) {
      assertEquals(v.mainCanvas.bounds, e.bounds, `${name}/${layer.id}: main canvas bounds`);
    }
    if (expectedFragments !== undefined && expectedFragments >= 0) {
      assertEquals(v.fragments.length, expectedFragments, `${name}/${layer.id}: fragments`);
    }
    if (Number.isFinite(e.maxError)) {
      assert(v.maxError <= e.maxError, `${name}/${layer.id}: max placement error ${v.maxError}px`);
    }
    if (e.ambiguousPeriod) {
      // Pixel-identical rows: any error must be a whole number of rows, never an arbitrary misalignment.
      for (const err of v.errors) {
        assert(
          Number.isFinite(err) && Math.abs(err / e.ambiguousPeriod - Math.round(err / e.ambiguousPeriod)) < 1e-9,
          `${name}/${layer.id}: error ${err}px is not a multiple of the ${e.ambiguousPeriod}px period`,
        );
      }
      assert(
        v.errors.some((err) => err > 0),
        `${name}: the scenario is meant to be ambiguous; if it is now solved, promote it to an exact test`,
      );
    } else if (e.limitation) {
      if (e.limitation !== 'cells') {
        assert(v.mismatched < v.covered * .1 && v.invented < v.covered * .1, `${name}: known limitation exceeded 10% wrong pixels`);
      }
    } else {
      assertEquals(v.invented, 0, `${name}/${layer.id}: pixels painted outside any observed viewport`);
      assertEquals(v.missing, 0, `${name}/${layer.id}: observed pixels missing from the canvas`);
      assertEquals(v.mismatched, 0, `${name}/${layer.id}: pixels that match no content version and no overlay`);
    }
    // Additive, ratcheted bounds on top of the branch above: default 0 (exact). A scenario with a known, measured
    // deviation declares maxMissing/maxInvented/maxMismatched/maxContaminated explicitly instead of loosening the checks
    // above; these can only be lowered over time, never silently raised by a passing run.
    assert(v.missing <= (e.maxMissing ?? 0), `${name}/${layer.id}: missing ${v.missing} exceeds ratchet ${e.maxMissing ?? 0}`);
    assert(v.invented <= (e.maxInvented ?? 0), `${name}/${layer.id}: invented ${v.invented} exceeds ratchet ${e.maxInvented ?? 0}`);
    assert(
      v.mismatched <= (e.maxMismatched ?? 0),
      `${name}/${layer.id}: mismatched ${v.mismatched} exceeds ratchet ${e.maxMismatched ?? 0}`,
    );
    // maxContaminated stays available as the combined ratchet (defaulting to the sum of the split ratchets below
    // when not declared explicitly), but a scenario with any overlay/dynamic contamination must declare the
    // split explicitly: maxContaminatedOverlay targets the world-consistency mask (0 unless a scenario proves
    // it cannot reach 0), maxContaminatedDynamic covers the page-space dynamics that are allowed to keep one moment.
    const maxOverlay = e.maxContaminatedOverlay ?? 0, maxDynamic = e.maxContaminatedDynamic ?? 0;
    assert(
      v.contaminatedOverlay <= maxOverlay,
      `${name}/${layer.id}: contaminatedOverlay ${v.contaminatedOverlay} exceeds ratchet ${maxOverlay}`,
    );
    assert(
      v.contaminatedDynamic <= maxDynamic,
      `${name}/${layer.id}: contaminatedDynamic ${v.contaminatedDynamic} exceeds ratchet ${maxDynamic}`,
    );
    assert(
      v.contaminated <= (e.maxContaminated ?? maxOverlay + maxDynamic),
      `${name}/${layer.id}: contaminated ${v.contaminated} exceeds ratchet ${e.maxContaminated ?? maxOverlay + maxDynamic}`,
    );
    // Precise overlay-contamination targets (docs/ARCHITECTURE.md §七, issue #2): a pixel is only
    // a genuine detection miss (contaminatedOverlayRecoverable, target 0 — see maxContaminatedOverlayRecoverable
    // doc) if its world position was observed clean somewhere; otherwise no observation in the recording could
    // ever have healed it (contaminatedOverlayUnobservable), which is a property of the scenario's own overlay
    // geometry, not of engine behaviour. The coherence check (measured unobservable pixels never exceed the
    // scenario's analytic ceiling) is unconditional — it would fail only if verify.ts's own classification were
    // inconsistent with its own analytic computation, never as a result of engine behaviour.
    assert(
      v.contaminatedOverlayUnobservable <= v.analyticUnobservable,
      `${name}/${layer.id}: contaminatedOverlayUnobservable ${v.contaminatedOverlayUnobservable} exceeds the scenario's own analytic ceiling ${v.analyticUnobservable}`,
    );
    assert(
      v.analyticUnobservable <= (e.maxContaminatedOverlayUnobservable ?? 0),
      `${name}/${layer.id}: analyticUnobservable ${v.analyticUnobservable} exceeds ratchet ${e.maxContaminatedOverlayUnobservable ?? 0}`,
    );
    assert(
      v.contaminatedOverlayRecoverable <= (e.maxContaminatedOverlayRecoverable ?? 0),
      `${name}/${layer.id}: contaminatedOverlayRecoverable ${v.contaminatedOverlayRecoverable} exceeds ratchet ${
        e.maxContaminatedOverlayRecoverable ?? 0
      }`,
    );
    assert(
      v.provisional <= (e.maxProvisional ?? 0),
      `${name}/${layer.id}: provisionalPixels ${v.provisional} exceeds ratchet ${e.maxProvisional ?? 0}`,
    );
    assert(v.torn <= (e.maxTorn ?? 0), `${name}/${layer.id}: torn ${v.torn} exceeds ratchet ${e.maxTorn ?? 0}`);
    assert(
      v.framesOnMain + v.framesOnFragments + v.skipped === result.project.renderedFrames,
      `${name}/${layer.id}: every frame accounted for`,
    );
    // Every fragment gets the same treatment as the main canvas above. A fragment containing a zoomed frame cannot be
    // pixel-checked (content is resampled); it only has to account for its frames and hold some observed pixels.
    for (const f of v.fragmentReports) {
      if (!f.pixelChecked) {
        const meta = v.fragments.find((c) => c.id === f.canvasId);
        assert(meta !== undefined && meta.observedPixels > 0, `${name}/${layer.id}/${f.canvasId}: zoomed fragment has no observed pixels`);
        continue;
      }
      assert(f.covered > 0, `${name}/${layer.id}/${f.canvasId}: fragment covers no pixels`);
      if (e.limitation) {
        assert(
          e.limitation === 'cells' || (f.mismatched < f.covered * .1 && f.invented < f.covered * .1),
          `${name}/${f.canvasId}: known limitation exceeded 10% wrong pixels`,
        );
      } else if (!e.ambiguousPeriod) {
        assertEquals(f.invented, 0, `${name}/${layer.id}/${f.canvasId}: pixels painted outside any observed viewport`);
        assertEquals(f.missing, 0, `${name}/${layer.id}/${f.canvasId}: observed pixels missing from the canvas`);
        assertEquals(f.mismatched, 0, `${name}/${layer.id}/${f.canvasId}: pixels that match no content version and no overlay`);
      }
      assert(
        f.missing <= (e.maxMissing ?? 0),
        `${name}/${layer.id}/${f.canvasId}: missing ${f.missing} exceeds ratchet ${e.maxMissing ?? 0}`,
      );
      assert(
        f.invented <= (e.maxInvented ?? 0),
        `${name}/${layer.id}/${f.canvasId}: invented ${f.invented} exceeds ratchet ${e.maxInvented ?? 0}`,
      );
      assert(
        f.mismatched <= (e.maxMismatched ?? 0),
        `${name}/${layer.id}/${f.canvasId}: mismatched ${f.mismatched} exceeds ratchet ${e.maxMismatched ?? 0}`,
      );
      assert(f.torn <= (e.maxTorn ?? 0), `${name}/${layer.id}/${f.canvasId}: torn ${f.torn} exceeds ratchet ${e.maxTorn ?? 0}`);
      assert(
        f.contaminatedOverlay <= maxOverlay,
        `${name}/${layer.id}/${f.canvasId}: contaminatedOverlay ${f.contaminatedOverlay} exceeds ratchet ${maxOverlay}`,
      );
      assert(
        f.contaminatedDynamic <= maxDynamic,
        `${name}/${layer.id}/${f.canvasId}: contaminatedDynamic ${f.contaminatedDynamic} exceeds ratchet ${maxDynamic}`,
      );
      assert(
        f.contaminated <= (e.maxContaminated ?? maxOverlay + maxDynamic),
        `${name}/${layer.id}/${f.canvasId}: contaminated ${f.contaminated} exceeds ratchet ${e.maxContaminated ?? maxOverlay + maxDynamic}`,
      );
    }
  }
  for (const overlay of scenario.overlays.filter((o) => o.kind === 'fixed')) {
    const rects = overlay.draw(renderFrame(scenario, 0).image, 0, 0);
    for (const rect of rects) {
      if (rect.width * rect.height < 4000) {
        continue;
      }
      const unlearned = e.unlearnedFixed?.includes(overlay.id) ?? false;
      let f: Awaited<ReturnType<typeof verifyFixed>>;
      try {
        f = await verifyFixed(result, rect, overlay.settled);
      } catch (error) {
        if (!unlearned || !(error instanceof Error) || !error.message.startsWith('No fixed canvas overlaps')) {
          throw error;
        }
        report.fixed[overlay.id] = { mismatched: 0, conflicts: 0, covered: 0, learned: false };
        continue;
      }
      assert(!unlearned, `${name}/${overlay.id}: a fixed canvas now covers this overlay; remove it from expect.unlearnedFixed`);
      report.fixed[overlay.id] = { mismatched: f.mismatched, conflicts: f.conflicts, covered: f.covered };
      if (!e.limitation) {
        assertEquals(f.mismatched, 0, `${name}/${overlay.id}: fixed pixels differ from the observed band`);
        if (overlay.settled === undefined) {
          assert(
            f.conflicts <= (e.maxFixedConflicts ?? 0),
            `${name}/${overlay.id}: a static band reported temporal conflicts (${f.conflicts})`,
          );
        } else {
          // Compare the bar at the edge's chosen observation, with the dynamic pointer removed.
          const chrome = await verifyFramedChrome(result, rect);
          assert(chrome.canvases > 0 && chrome.compared > 0, `${name}/${overlay.id}: no framed print shows the band`);
          assertEquals(chrome.mismatched, 0, `${name}/${overlay.id}: the framed print's chrome differs from its reference frame`);
        }
        assert(f.covered >= rect.width * rect.height * .5, `${name}/${overlay.id}: fixed canvas covers too little of the band`);
      }
    }
  }
  return report;
}
export async function writeReport(reports: ScenarioReport[], file: string): Promise<void> {
  await Deno.mkdir('test-results', { recursive: true });
  await Deno.writeTextFile(
    `test-results/${file}`,
    JSON.stringify(
      {
        generated: new Date().toISOString(),
        runtime: `Deno ${Deno.version.deno}`,
        note:
          'Synthetic ground-truth scenarios: max placement error, missing/invented/mismatched pixels are exact counts against the generating world, not similarity scores.',
        reports,
      },
      null,
      2,
    ),
  );
}
const SHARD_COUNT = 4;
/** Report-file label for shard index 0..SHARD_COUNT-1, in order — derived alongside the index in registerShard()
 *  below so a shard's number, its scenario slice and its report label can never drift apart from each other. */
const SHARD_LABELS = ['a', 'b', 'c', 'd'] as const;
if (SHARD_LABELS.length !== SHARD_COUNT) {
  throw new Error(`SHARD_LABELS has ${SHARD_LABELS.length} entries but SHARD_COUNT is ${SHARD_COUNT}`);
}
/** A deterministic, order-preserving slice of the catalogue: shard `index` of `count` gets
 *  SCENARIO_CATALOGUE[floor(n·index/count) .. floor(n·(index+1)/count)). Every entry lands in exactly one shard by
 *  construction, for any `count` that evenly (or near-evenly) divides the catalogue. */
function shardSlice(index: number, count: number): readonly string[] {
  const n = SCENARIO_CATALOGUE.length;
  const start = Math.floor(n * index / count), end = Math.floor(n * (index + 1) / count);
  return SCENARIO_CATALOGUE.slice(start, end);
}
// Self-check, run once at import time (pure and cheap — no dependency on the other shard files having run, which
// matters under `deno test --parallel`'s per-file process isolation). Two independent things are checked: (1) the
// floor(n·i/c) arithmetic is a true partition of SCENARIO_CATALOGUE for SHARD_COUNT shards — catches the catalogue
// changing under a stale SHARD_COUNT; (2) tests/unit contains exactly the files scenarios-1.test.ts..
// scenarios-SHARD_COUNT.test.ts — catches a shard file added, removed or duplicated (registerShard() below derives
// each file's own shard index from its filename, so (1) alone can no longer catch that: every index it can ever
// see is a real, distinct index by construction, whether or not the right set of files registered it).
(() => {
  const seen = new Map<string, number>();
  for (let i = 0; i < SHARD_COUNT; i++) {
    for (const name of shardSlice(i, SHARD_COUNT)) seen.set(name, (seen.get(name) ?? 0) + 1);
  }
  const missing = SCENARIO_CATALOGUE.filter((name) => !seen.has(name));
  const duplicated = [...seen].filter(([, count]) => count > 1).map(([name]) => name);
  if (missing.length || duplicated.length) {
    throw new Error(`scenario shard partition is broken: missing=[${missing.join(',')}] duplicated=[${duplicated.join(',')}]`);
  }
  const dir = fromFileUrl(new URL('../unit/', import.meta.url));
  const expected = new Set(Array.from({ length: SHARD_COUNT }, (_, i) => `scenarios-${i + 1}.test.ts`));
  const found = new Set<string>();
  for (const entry of Deno.readDirSync(dir)) {
    if (/^scenarios-\d+\.test\.ts$/.test(entry.name)) found.add(entry.name);
  }
  const extra = [...found].filter((f) => !expected.has(f));
  const absent = [...expected].filter((f) => !found.has(f));
  if (extra.length || absent.length) {
    throw new Error(
      `tests/unit scenario shard files don't match SHARD_COUNT=${SHARD_COUNT}: missing=[${absent.join(',')}] extra=[${extra.join(',')}]`,
    );
  }
})();
/** Registers one Deno.test per scenario in the shard whose number is parsed out of `callerUrl` (the registering
 *  test file's own import.meta.url, e.g. ".../tests/unit/scenarios-3.test.ts" → shard index 2), plus a final
 *  "write report" test persisting test-results/scenarios-<label>.json. Deriving the index from the caller's own
 *  filename (instead of a hand-passed index/count pair) means a shard file can no longer register the wrong slice,
 *  duplicate another file's slice, or use a stale `count` — the self-check above then only has to confirm the set
 *  of files is exactly scenarios-1..SHARD_COUNT. */
export function registerShard(callerUrl: string): void {
  const match = /scenarios-(\d+)\.test\.ts$/.exec(callerUrl);
  const n = match ? Number(match[1]) : NaN;
  if (!Number.isInteger(n) || n < 1 || n > SHARD_COUNT) {
    throw new Error(`registerShard: caller ${callerUrl} is not one of tests/unit/scenarios-1..${SHARD_COUNT}.test.ts`);
  }
  const index = n - 1, label = SHARD_LABELS[index];
  const names = shardSlice(index, SHARD_COUNT), reports: ScenarioReport[] = [];
  for (const name of names) {
    Deno.test(`scenario ${name}: exact placement, pixel identity, coverage set equality, fragments and diagnostics`, async () => {
      reports.push(await checkScenario(name));
    });
  }
  Deno.test(`scenario group ${label}: write report`, async () => {
    await writeReport(reports, `scenarios-${label}.json`);
  });
}
