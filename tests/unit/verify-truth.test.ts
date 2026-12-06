import { assert, assertEquals } from '@std/assert';
import type { Region } from '../../src/types.ts';
import { buildScenario } from '../../src/synthetic/scenarios.ts';
import { verifyTruth } from '../../src/synthetic/verify.ts';
import { runScenario, verifyLayer } from '../support/run.ts';

// Failure cases for the count of a layer against the scenario alone (`verifyTruth`), written before it was wired into
// the scenario checks: it must agree with `verifyLayer` on an exact run; it must not call a page pixel missing because
// a pointer or a bubble passed over it once; and where the engine drew a region smaller than the page, it must count
// the page it lost, which `verifyLayer` cannot see, because it takes the expected pixels from the engine's own atlas.

Deno.test('verifyTruth: an exact run has nothing missing or invented, as verifyLayer says', async () => {
  const s = buildScenario('vertical');
  const run = await runScenario(s, s.settings ?? {});
  try {
    const v = await verifyLayer(run, s.layers[0]), t = await verifyTruth(run, s.layers[0]);
    assertEquals([v.missing, v.invented], [0, 0]);
    assertEquals([t.missing, t.invented, t.wrongValue], [0, 0, 0]);
    assertEquals(t.covered, v.covered);
  } finally {
    run.dispose();
  }
});

Deno.test('verifyTruth: a page pixel an overlay covered in some frames is not missing', async () => {
  const s = buildScenario('dynamic');
  const run = await runScenario(s, s.settings ?? {});
  try {
    const t = await verifyTruth(run, s.layers[0]);
    assertEquals([t.missing, t.invented], [0, 0]);
  } finally {
    run.dispose();
  }
});

Deno.test('verifyTruth: a page region drawn 40 px too narrow is missing to the truth count, not to verifyLayer', async () => {
  const s = buildScenario('vertical');
  const W = s.width, H = s.height, top = s.layers[0].viewport.y;
  const regions: Region[] = [
    { id: 'bar', name: '固定界面', kind: 'fixed', rect: { x: 0, y: 0, width: W, height: top } },
    { id: 'page', name: '内容画布 1', kind: 'moving', rect: { x: 40, y: top, width: W - 40, height: H - top } },
  ];
  const run = await runScenario(s, { ...s.settings, regions });
  try {
    const v = await verifyLayer(run, s.layers[0]), t = await verifyTruth(run, s.layers[0]);
    assertEquals(v.missing, 0, 'verifyLayer expects only what the atlas gave the page');
    assert(t.missing >= 40 * (H - top), `truth missing ${t.missing}`);
    assert(t.missingContent > 0, 'the lost column holds page content');
    assertEquals(t.invented, 0);
  } finally {
    run.dispose();
  }
});
