import { assert, assertEquals } from '@std/assert';
import type { VotingVerdict } from '../../src/core/wasm.ts';
import { rasterRows } from '../../src/export/png.ts';
import { TileStore } from '../../src/storage/tiles.ts';
import { floatingThread } from '../../src/synthetic/scenarios.ts';
import { renderFrame } from '../../src/synthetic/world.ts';
import { runScenario } from '../support/run.ts';

for (const mode of ['spring', 'rigid', 'thin'] as const) {
  Deno.test(`floating footer registration: ${mode}`, async () => {
    const scene = floatingThread(mode), layer = scene.layers[0], last = layer.path.length - 1;
    const run = await runScenario(scene, scene.settings);
    const tiles = new TileStore(run.store, run.tileSize);
    try {
      const body = run.regions.find((r) => r.kind === 'moving')!;
      const canvas = run.canvases.find((c) => c.layer === body.id && c.fragment === 0 && c.kind === 'moving')!;
      const foot = run.regions.find((r) => r.kind === 'fixed' && r.rect.y === 448)!;
      assertEquals(foot.rect, { x: 0, y: 448, width: scene.width, height: 96 });
      assertEquals(body.rect.y + body.rect.height, foot.rect.y);
      const code = run.atlas.code(foot);
      for (const epoch of run.atlas.starts) {
        assert(run.atlas.labelsAt(epoch).subarray(448 * scene.width).every((c) => c === code));
      }

      // The majority (lower) material has a known trajectory during the spring.
      const expected = layer.path.map((p) => [p.x, p.y - layer.path[0].y]);
      const observed = run.observations.map((o) => {
        const p = o.decisions.find((d) => d.placement.layer === body.id)!.placement;
        assertEquals(p.canvasId, canvas.id);
        return [p.x, p.y];
      });
      assertEquals(observed, expected);
      // Consistency votes are consumed by render. Their box has a one-cell gutter around the owned page.
      const verdict = (await run.store.get<Record<string, VotingVerdict>>('consistency/0000000000'))![body.id];
      assertEquals(verdict.y0 + verdict.h - 1, Math.ceil(foot.rect.y / run.engine.factor));
      // A distinct card heading at each hold. Read it at its true world position,
      // independently of the solver pose or the atlas's coverage claim.
      for (const frame of [0, last]) {
        const pose = layer.path[frame].y, titleY = 38 + 168 * Math.ceil((pose + 80 - 38) / 168);
        const y = titleY - pose, truth = renderFrame(scene, frame).image;
        const rect = { x: 46, y: titleY - layer.path[0].y, width: 280, height: 12 };
        let rowCount = 0, ink = 0;
        for await (const row of rasterRows(tiles, canvas.id, rect)) {
          const at = ((y + rowCount++) * scene.width + rect.x) * 4;
          for (let x = 0; x < rect.width; x++) if (truth.data[at + x * 4] < 90) ink++;
          assertEquals([...row], [...truth.data.subarray(at, at + rect.width * 4)]);
        }
        assertEquals(rowCount, rect.height);
        assert(ink > 0, 'the hold must contain a text row');
      }
    } finally {
      tiles.free();
      run.dispose();
    }
  });
}
