import React, { useMemo } from "react";

// GF(256) log / antilog tables for QR Reed-Solomon (primitive poly 0x11d)
const EXP = new Uint16Array(512);
const LOG = new Uint16Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i++) {
    EXP[i] = x;
    LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) EXP[i] = EXP[i - 255];
})();

// EC Level M spec V1..V9: [totalCw, ecCwPerBlk, g1Blks, g1DataCw, g2Blks, g2DataCw]
const VERSION_M: Array<readonly [number, number, number, number, number, number] | null> = [
  null,
  [26, 10, 1, 16, 0, 0],
  [44, 16, 1, 28, 0, 0],
  [70, 26, 1, 44, 0, 0],
  [100, 18, 2, 32, 0, 0],
  [134, 24, 2, 43, 0, 0],
  [172, 16, 4, 27, 0, 0],
  [196, 18, 4, 31, 0, 0],
  [242, 22, 2, 38, 2, 39],
  [292, 22, 3, 36, 2, 37],
];

const ALIGN_CENTERS: ReadonlyArray<readonly number[]> = [
  [],
  [],
  [6, 18],
  [6, 22],
  [6, 26],
  [6, 30],
  [6, 34],
  [6, 22, 38],
  [6, 24, 42],
  [6, 26, 46],
];

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  return EXP[LOG[a] + LOG[b]];
}

function rsGenerator(deg: number): number[] {
  let gen = [1];
  for (let i = 0; i < deg; i++) {
    const root = EXP[i];
    const next = new Array<number>(gen.length + 1).fill(0);
    for (let j = 0; j < gen.length; j++) {
      next[j] ^= gen[j];
      next[j + 1] ^= gfMul(gen[j], root);
    }
    gen = next;
  }
  return gen;
}

function rsRemainder(data: number[], gen: number[], ecLen: number): number[] {
  const rem = new Array<number>(ecLen).fill(0);
  for (const b of data) {
    const factor = b ^ rem[0];
    rem.shift();
    rem.push(0);
    for (let j = 0; j < ecLen; j++) {
      rem[j] ^= gfMul(gen[j + 1], factor);
    }
  }
  return rem;
}

function encodeQrPath(text: string, quiet: number): { total: number; path: string } {
  const bytes = new TextEncoder().encode(text);
  let version = -1;
  for (let v = 1; v < VERSION_M.length; v++) {
    const spec = VERSION_M[v]!;
    const cap = spec[2] * spec[3] + spec[4] * spec[5];
    const maxInput = Math.floor((cap * 8 - 12) / 8);
    if (bytes.length <= maxInput) {
      version = v;
      break;
    }
  }
  if (version < 0) return { total: 21, path: "" };

  const spec = VERSION_M[version]!;
  const dataCap = spec[2] * spec[3] + spec[4] * spec[5];
  const bits = new Uint8Array(dataCap * 8);
  let bp = 0;
  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i--) bits[bp++] = (val >>> i) & 1;
  };
  pushBits(0b0100, 4);
  pushBits(bytes.length, 8);
  for (const b of bytes) pushBits(b, 8);
  bp += Math.min(4, bits.length - bp);
  while (bp & 7) bp++;

  const dataCw: number[] = [];
  for (let i = 0; i < bp / 8; i++) {
    let val = 0;
    for (let b = 0; b < 8; b++) val = (val << 1) | bits[i * 8 + b];
    dataCw.push(val);
  }
  let toggle = true;
  while (dataCw.length < dataCap) {
    dataCw.push(toggle ? 0xec : 0x11);
    toggle = !toggle;
  }

  const [, ecLen, g1B, g1L, g2B, g2L] = spec;
  const gen = rsGenerator(ecLen);
  const dBlocks: number[][] = [];
  const eBlocks: number[][] = [];
  let off = 0;
  for (let b = 0; b < g1B + g2B; b++) {
    const len = b < g1B ? g1L : g2L;
    const slice = dataCw.slice(off, off + len);
    off += len;
    dBlocks.push(slice);
    eBlocks.push(rsRemainder(slice, gen, ecLen));
  }
  const allCw: number[] = [];
  const maxL = Math.max(g1L, g2L);
  for (let i = 0; i < maxL; i++) {
    for (const db of dBlocks) if (i < db.length) allCw.push(db[i]);
  }
  for (let i = 0; i < ecLen; i++) {
    for (const eb of eBlocks) allCw.push(eb[i]);
  }

  const n = version * 4 + 17;
  const base = Array.from({ length: n }, () => new Uint8Array(n));
  const fn = Array.from({ length: n }, () => new Uint8Array(n));
  const setFn = (x: number, y: number, d: boolean) => {
    base[y][x] = d ? 1 : 0;
    fn[y][x] = 1;
  };

  for (let i = 0; i < n; i++) {
    setFn(6, i, i % 2 === 0);
    setFn(i, 6, i % 2 === 0);
  }
  const drawFinder = (lx: number, ty: number) => {
    for (let dy = -1; dy <= 7; dy++) {
      for (let dx = -1; dx <= 7; dx++) {
        const x = lx + dx;
        const y = ty + dy;
        if (x < 0 || y < 0 || x >= n || y >= n) continue;
        const dist = Math.max(Math.abs(dx - 3), Math.abs(dy - 3));
        setFn(x, y, dist !== 2 && dist !== 4);
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(n - 7, 0);
  drawFinder(0, n - 7);

  const centers = ALIGN_CENTERS[version];
  for (const cy of centers) {
    for (const cx of centers) {
      if ((cx < 9 && cy < 9) || (cx > n - 10 && cy < 9) || (cx < 9 && cy > n - 10)) continue;
      for (let dy = -2; dy <= 2; dy++) {
        for (let dx = -2; dx <= 2; dx++) {
          setFn(cx + dx, cy + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
        }
      }
    }
  }
  setFn(8, 4 * version + 9, true);
  for (let i = 0; i <= 8; i++) {
    if (i !== 6) {
      fn[8][i] = 1;
      fn[i][8] = 1;
    }
  }
  for (let i = n - 8; i < n; i++) {
    fn[8][i] = 1;
    fn[i][8] = 1;
  }
  if (version >= 7) {
    let rem = version;
    for (let i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >>> 11) * 0x1f25);
    const vbits = (version << 12) | rem;
    for (let i = 0; i < 18; i++) {
      const d = ((vbits >>> i) & 1) !== 0;
      const a = n - 11 + (i % 3);
      const b = Math.floor(i / 3);
      setFn(a, b, d);
      setFn(b, a, d);
    }
  }

  let bitIdx = 0;
  const totalBits = allCw.length * 8;
  let dirUp = -1;
  let y = n - 1;
  for (let right = n - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    while (y >= 0 && y < n) {
      for (let dx = 0; dx <= 1; dx++) {
        const x = right - dx;
        if (!fn[y][x]) {
          let dark = 0;
          if (bitIdx < totalBits) {
            dark = (allCw[bitIdx >>> 3] >>> (7 - (bitIdx & 7))) & 1;
            bitIdx++;
          }
          base[y][x] = dark;
        }
      }
      y += dirUp;
    }
    dirUp = -dirUp;
    y += dirUp;
  }

  let bestPenalty = Infinity;
  let best = base;
  for (let mask = 0; mask < 8; mask++) {
    const m = base.map((row) => Uint8Array.from(row));
    for (let r = 0; r < n; r++) {
      for (let c = 0; c < n; c++) {
        if (fn[r][c]) continue;
        const inv =
          mask === 0 ? (r + c) % 2 === 0
          : mask === 1 ? r % 2 === 0
          : mask === 2 ? c % 3 === 0
          : mask === 3 ? (r + c) % 3 === 0
          : mask === 4 ? (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0
          : mask === 5 ? ((r * c) % 2 + (r * c) % 3) === 0
          : mask === 6 ? (((r * c) % 2 + (r * c) % 3) % 2) === 0
          : (((r + c) % 2 + (r * c) % 3) % 2) === 0;
        if (inv) m[r][c] ^= 1;
      }
    }
    let rem = mask;
    for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
    const fbits = ((mask << 10) | rem) ^ 0x5412;
    for (let i = 0; i <= 5; i++) m[8][i] = (fbits >>> (14 - i)) & 1;
    m[8][7] = (fbits >>> 8) & 1;
    m[8][8] = (fbits >>> 7) & 1;
    m[7][8] = (fbits >>> 6) & 1;
    for (let i = 9; i < 15; i++) m[14 - i][8] = (fbits >>> (14 - i)) & 1;
    for (let i = 0; i <= 7; i++) m[n - 1 - i][8] = (fbits >>> (14 - i)) & 1;
    for (let i = 8; i < 15; i++) m[8][n - 15 + i] = (fbits >>> (14 - i)) & 1;

    let penalty = 0;
    for (let r = 0; r < n; r++) {
      let run = 1;
      for (let c = 1; c < n; c++) {
        if (m[r][c] === m[r][c - 1]) {
          run++;
          if (run === 5) penalty += 3;
          else if (run > 5) penalty += 1;
        } else run = 1;
      }
    }
    for (let c = 0; c < n; c++) {
      let run = 1;
      for (let r = 1; r < n; r++) {
        if (m[r][c] === m[r - 1][c]) {
          run++;
          if (run === 5) penalty += 3;
          else if (run > 5) penalty += 1;
        } else run = 1;
      }
    }
    for (let r = 0; r < n - 1; r++) {
      for (let c = 0; c < n - 1; c++) {
        const v = m[r][c];
        if (v === m[r][c + 1] && v === m[r + 1][c] && v === m[r + 1][c + 1]) penalty += 3;
      }
    }
    let dark = 0;
    for (const row of m) for (const b of row) dark += b;
    penalty += Math.floor(Math.abs(dark * 20 - n * n * 10) / (n * n)) * 10;

    if (penalty < bestPenalty) {
      bestPenalty = penalty;
      best = m;
    }
  }

  const parts: string[] = [];
  for (let r = 0; r < n; r++) {
    let start = -1;
    for (let c = 0; c <= n; c++) {
      const dark = c < n && best[r][c] === 1;
      if (dark && start < 0) start = c;
      else if (!dark && start >= 0) {
        const w = c - start;
        parts.push(`M${start + quiet},${r + quiet}h${w}v1h-${w}z`);
        start = -1;
      }
    }
  }
  return { total: n + quiet * 2, path: parts.join("") };
}

export const QrCodeSvg: React.FC<{
  value: string;
  size?: number;
  quietZone?: number;
  className?: string;
}> = ({ value, size = 148, quietZone = 1, className = "" }) => {
  const { total, path } = useMemo(
    () => encodeQrPath(value || "https://raja", quietZone),
    [value, quietZone]
  );
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox={`0 0 ${total} ${total}`}
      width={size}
      height={size}
      shapeRendering="crispEdges"
      className={className}
      role="img"
      aria-label="QR Code"
    >
      <rect width={total} height={total} fill="#ffffff" />
      <path d={path} fill="#0f172a" />
    </svg>
  );
};
