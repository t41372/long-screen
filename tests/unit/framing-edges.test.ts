import { assert, assertEquals } from '@std/assert';
import { rasterRows } from '../../src/export/png.ts';
import { TileStore } from '../../src/storage/tiles.ts';
import { buildScenario } from '../../src/synthetic/scenarios.ts';
import { constantFrames, fillRGBA, linearPath, renderFrame } from '../../src/synthetic/world.ts';
import { runScenario } from '../support/run.ts';

Deno.test('framing: a return reaches the top before the recording ends', async () => {
  const s = buildScenario('inset-glass-footer'), layer = s.layers[0];
  layer.path = linearPath([{ x: 0, y: 160 }, { x: 0, y: 0 }, { x: 0, y: 448 }, { x: 0, y: 340 }], [10, 28, 9]);
  s.frames = constantFrames(layer.path.length);
  const header = s.overlays[0], draw = header.draw;
  header.draw = (frame, index, time) => {
    const rects = draw(frame, index, time);
    // A label seen through the glass is different at the start, turn and end.
    fillRGBA(frame, { x: 20, y: 6, width: 32, height: 14 }, [layer.path[index].y % 251, 78, 122]);
    return rects;
  };
  const r = await runScenario(s);
  try {
    const print = r.canvases.find((c) => c.kind === 'presentation' && c.fragment === 0)!;
    assertEquals(print.presentation?.bands?.top?.frame, 10);
    const tiles = new TileStore(r.store, r.tileSize);
    try {
      const truth = renderFrame(s, 10).image;
      let y = 0;
      for await (const row of rasterRows(tiles, print.id, { x: 0, y: 0, width: s.width, height: 41 })) {
        assertEquals([...row], [...truth.data.subarray(y * s.width * 4, (y + 1) * s.width * 4)]);
        y++;
      }
      assertEquals(y, 41);
    } finally {
      tiles.free();
    }
  } finally {
    r.dispose();
  }
});

Deno.test('an outlined floating control leaves moving page text visible below it', async () => {
  const s = buildScenario('inset-glass-footer'), layer = s.layers[0];
  layer.path = linearPath([{ x: 0, y: 0 }, { x: 0, y: 240 }], 60);
  s.frames = constantFrames(layer.path.length);
  // A slower path leaves partners for the letters under the control. At the
  // bottom extreme the last line was never visible above this control.
  layer.world.fill({ x: 0, y: 510, width: s.width, height: 300 }, [244, 244, 244]);
  for (let y = 515; y < 800; y += 16) layer.world.textLine(12, y, s.width - 24, 200 + y, [24, 24, 24], 1);
  const r = await runScenario(s);
  try {
    const canvas = r.canvases.find((c) => c.kind === 'moving' && c.fragment === 0)!;
    const print = r.canvases.find((c) => c.presentation?.sourceCanvas === canvas.id);
    assert(!print?.presentation?.bands?.bottom, 'a readable line below the control was turned into a footer');
    const tiles = new TileStore(r.store, r.tileSize);
    try {
      const last = layer.path.length - 1, truth = renderFrame(s, last).image;
      let ink = 0, found = 0;
      for await (const row of rasterRows(tiles, canvas.id, { x: 160, y: 240 + 532, width: 64, height: 12 })) {
        const y = 532 + found++;
        for (let x = 0; x < 64; x++) {
          const source = (y * s.width + 160 + x) * 4;
          if (truth.data[source] < 40) {
            ink++;
            assertEquals([...row.subarray(x * 4, x * 4 + 4)], [...truth.data.subarray(source, source + 4)]);
          }
        }
      }
      assertEquals(found, 12);
      assert(ink > 0, 'the source must actually show ink under the floating control');
    } finally {
      tiles.free();
    }
  } finally {
    r.dispose();
  }
});

Deno.test('a footer preserves earlier margin ink after the page reverses', async () => {
  const s = buildScenario('inset-glass-footer'), layer = s.layers[0];
  layer.path = linearPath([0, 1188, 1248, 936, 936].map((y) => ({ x: 0, y })), [62, 30, 22, 18]);
  s.frames = constantFrames(layer.path.length);
  layer.world.fill({ x: 0, y: 1437, width: s.width, height: 90 }, [244, 244, 244]);
  layer.world.fill({ x: 0, y: 1740, width: s.width, height: 75 }, [244, 244, 244]);
  layer.world.textLine(12, 1775, s.width - 24, 1973, [24, 24, 24], 1);
  const r = await runScenario(s, { framing: 'region' });
  const tiles = new TileStore(r.store, r.tileSize);
  try {
    const canvas = r.canvases.find((c) => c.kind === 'moving' && c.fragment === 0)!;
    const frame = 92, truth = renderFrame(s, frame).image;
    const rect = { x: 16, y: 1248 + 528, width: s.width - 32, height: 16 };
    let y = 528, ink = 0, exact = 0;
    for await (const row of rasterRows(tiles, canvas.id, rect)) {
      for (let x = 0; x < rect.width; x++) {
        const i = (y * s.width + x + rect.x) * 4;
        if (truth.data.subarray(i, i + 3).every((c) => c < 65)) {
          ink++;
          if (row.subarray(x * 4, x * 4 + 4).every((c, k) => c === truth.data[i + k])) exact++;
        }
      }
      y++;
    }
    assertEquals([y, ink], [s.height, 1572]);
    assert(exact >= 1536, `only ${exact} of ${ink} earlier ink pixels survived in the moving canvas`);
  } finally {
    tiles.free();
    r.dispose();
  }
});

Deno.test('band provenance ends where the returned page overwrites a collapsed toolbar', async () => {
  const s = buildScenario('toolbar-collapse'), layer = s.layers[0];
  layer.path = linearPath([48, 950, 1100, 0, 0].map((y) => ({ x: 0, y })), [32, 12, 58, 15]);
  layer.viewports = layer.path.map((_, i) => {
    const y = i < 30 ? 96 : 48;
    return { ...layer.viewport, y, height: s.height - y };
  });
  s.frames = constantFrames(layer.path.length);
  const r = await runScenario(s);
  const tiles = new TileStore(r.store, r.tileSize);
  try {
    const canvas = r.canvases.find((c) => c.kind === 'presentation' && c.fragment === 0)!;
    const truth = renderFrame(s, 0).image;
    let y = 0, wrongTop = 0, changedBelow = 0;
    for await (const row of rasterRows(tiles, canvas.id, { x: 0, y: 0, width: s.width, height: 96 })) {
      for (let i = 0; i < row.length; i += 4) {
        const start = y * s.width * 4 + i;
        if (y < 48) {
          if (row.subarray(i, i + 4).some((c, k) => c !== truth.data[start + k])) wrongTop++;
        } else if (row.subarray(i, i + 3).some((c, k) => Math.abs(c - truth.data[start + k]) > 8)) {
          changedBelow++;
        }
      }
      y++;
    }
    assertEquals([y, wrongTop, changedBelow], [96, 0, 29607]);
    assertEquals(canvas.presentation?.bands?.top, { frame: 0, height: 48 });
  } finally {
    tiles.free();
    r.dispose();
  }
});
