import { constantFrames, type Layer, type RGB, type Scenario, World } from './world.ts';

/** A thread with recurring preview cards and distinguishable message text between them. */
export function springyThread(): Scenario {
  const width = 540, height = 1200, top = 110, bottom = 107;
  const viewport = { x: 0, y: top, width, height: height - top - bottom };
  const background: RGB = [247, 247, 247];
  const world = new World(width, 4000, background);
  for (let i = 0; i < 15; i++) {
    const x = i % 5 ? 38 : 92, y = 60 + i * 247;
    world.fill({ x, y, width: 377, height: 82 }, [218, 218, 221]);
    world.textLine(x + 16, y + 12, 265, 7, [24, 24, 30], 1.4);
    world.fill({ x: x + 4, y: y + 47, width: 369, height: 2 }, [152, 154, 160]);
    world.textLine(x + 16, y + 56, 145, 11, [49, 50, 61], 1.1);
    world.textLine(198, y + 92, 120, 37 + i, [97, 97, 103], 1.1);
    world.fill({ x, y: y + 114, width: 377, height: 121 }, i % 4 === 1 ? [209, 218, 222] : [230, 232, 235]);
    for (let line = 0; line < 4; line++) {
      world.textLine(x + 12, y + 125 + 25 * line, 340 - line * 12, 876 * i + 7 + line, [24, 24, 40], 1.35);
    }
  }

  const steps = [
    0,
    0,
    0,
    0,
    0,
    0,
    35,
    45,
    55,
    62,
    58,
    55,
    51,
    49,
    45,
    38,
    24,
    8,
    0,
    -12,
    -23,
    -38,
    -48,
    -45,
    -39,
    -36,
    -31,
    -24,
    -12,
    -3,
    35,
    45,
    58,
    69,
    78,
    75,
    70,
    68,
    62,
    58,
    54,
    48,
    43,
    30,
    14,
    6,
    1,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
  ];
  let y = 220;
  const path = steps.map((step) => ({ x: 0, y: y += step }));
  const lag = [.67, .08, .60, 0, 0, .08, .55, .08];
  const layer: Layer = {
    id: 'body',
    viewport,
    world,
    path,
    // The center follows the scroll. During a brief spring response, some rows still show the earlier location.
    // Each band has its own phase. When the response ends, the whole viewport again shows the rigid base world.
    rowOffset: (row, frame) => {
      if (frame < 8 || frame > 11) {
        return 0;
      }
      const part = Math.floor(row * lag.length / viewport.height);
      const phase = (frame + part) % 2 === 0 ? 1 : 0;
      return -Math.round(steps[frame] * lag[part] * (.08 + .24 * phase));
    },
  };
  const header = new World(width, top, [250, 250, 250]);
  const composer = new World(width, bottom, [246, 246, 246]);
  header.textLine(25, 39, 220, 87, [25, 25, 30], 2);
  composer.stroke({ x: 112, y: 30, width: 393, height: 50 }, [150, 150, 156]);
  composer.textLine(140, 44, 193, 49, [77, 77, 84], 1.4);
  return {
    name: 'springy-thread',
    description: '重复的预览卡片和不同的消息。拖动时各行以不同幅度滞后，最后停下后整页回到同一坐标系。',
    width,
    height,
    background,
    layers: [layer],
    overlays: [header, composer].map((band, i) => ({
      id: i ? 'composer' : 'header',
      kind: 'fixed' as const,
      draw: (frame) => {
        const y = i ? height - bottom : 0;
        frame.data.set(band.data, y * width * 4);
        return [{ x: 0, y, width, height: band.height }];
      },
    })),
    frames: constantFrames(path.length, 60),
    settings: { analysisSize: 240 },
    expect: {
      fragments: { body: 0 },
      // Four moving observations use different row phases. The rendered canvas still covers
      // the exact viewport union. Of its 1,085,940 pixels, 115 retain a warped observation.
      limitation: true,
      maxMismatched: 115,
      maxError: 3,
      status: 'complete',
      factor: 5,
      diagnostics: { present: [], absent: ['UNPLACED_FRAGMENT', 'SCALE_CHANGE_FRAGMENT', 'PROCESSING_ERROR'] },
    },
  };
}
