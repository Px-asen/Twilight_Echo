// Original deterministic jacket for pixel and identity checks. Each recording takes one of two editions.
const { PNG } = require('pngjs')
exports.jacket = (variant = 0) => {
  const img = new PNG({ width: 640, height: 640 }),
    palettes = [
      [
        [26, 43, 59],
        [245, 167, 98],
        [74, 139, 146],
        [214, 223, 193]
      ],
      [
        [46, 31, 66],
        [236, 129, 147],
        [143, 105, 164],
        [244, 205, 146]
      ],
      [
        [24, 65, 61],
        [249, 202, 121],
        [53, 121, 113],
        [232, 231, 197]
      ]
    ]
  const [sky, sun, water, ink] = palettes[variant % 3]
  for (let y = 0; y < 640; y++)
    for (let x = 0; x < 640; x++) {
      let c = sky
      const horizon = 352 + 16 * Math.sin(x / 180 + variant / 2)
      if (Math.hypot(x - 414, y - 213) < 82) c = sun
      if (y > horizon) c = water
      if (y > horizon && (y - horizon + x / 63 + 7 * Math.sin(x / 26 + y / 53)) % 28 < 3) c = ink
      if ((x < 49 && x > 38 && y > 42 && y < 302) || (x > 58 && x < 64 && y > 44 && y < 160))
        c = ink
      const i = (y * 640 + x) * 4
      img.data[i] = c[0]
      img.data[i + 1] = c[1]
      img.data[i + 2] = c[2]
      img.data[i + 3] = 255
    }
  return PNG.sync.write(img)
}
