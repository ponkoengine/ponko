// The canvas web/index.html gives the engine (its CANVAS_ID in src/web.rs).
export const GAME_CANVAS = "canvas#ponko";

/** Color and luminance statistics shared by the browser smoke runners. */
export function pixelStats(data, width, height) {
  const counts = new Map();
  for (let i = 0; i < data.length; i += 4) {
    const key = (data[i] << 16) | (data[i + 1] << 8) | data[i + 2];
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const pixels = data.length / 4;
  let top = 0;
  let common = 0;
  for (const [key, count] of counts) {
    if (count > top) [top, common] = [count, key];
  }
  // How much of the picture clearly differs from its most common color
  // (antialiasing and dithering don't count), and how bright it is: a
  // frame that is one flat color with a line of text, or nearly black,
  // has drawn little of the game.
  const [cr, cg, cb] = [(common >> 16) & 255, (common >> 8) & 255, common & 255];
  const luma = new Uint32Array(256);
  let apart = 0;
  let colorful = 0;
  let lumaSum = 0;
  for (let i = 0; i < data.length; i += 4) {
    const [r, g, b] = [data[i], data[i + 1], data[i + 2]];
    if (Math.abs(r - cr) + Math.abs(g - cg) + Math.abs(b - cb) > 32) {
      apart++;
      // Not grey: a sprite, a particle, a colored line, not white text.
      if (Math.max(r, g, b) - Math.min(r, g, b) > 40) colorful++;
    }
    const y = Math.round(0.2126 * r + 0.7152 * g + 0.0722 * b);
    luma[y]++;
    lumaSum += y;
  }
  let brightest = 255;
  for (let seen = 0, y = 255; y >= 0; y--) {
    seen += luma[y];
    if (seen >= pixels / 100) {
      brightest = y;
      break;
    }
  }
  return {
    width,
    height,
    colors: counts.size,
    foreground: (pixels - top) / pixels,
    spread: apart / pixels,
    colorful: colorful / pixels,
    luma: lumaSum / pixels / 255,
    brightLuma: brightest / 255,
  };
}
