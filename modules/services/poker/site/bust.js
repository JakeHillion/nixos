(() => {
  "use strict";

  const plum = "#392643";
  const lilac = "#f2e5ff";
  const rainbow = ["#ff799e", "#ffb462", "#ffdf79", "#65d8a9", "#65c6ee", "#b392ff"];
  const tau = Math.PI * 2;
  const clamp = (n, min = 0, max = 1) => Math.max(min, Math.min(max, n));
  const ramp = (t, a, b) => clamp((t - a) / (b - a));
  const ease = (p) => p * p * (3 - 2 * p);
  const rand = (a, b) => a + Math.random() * (b - a);
  const pick = (items) => items[Math.floor(Math.random() * items.length)];
  const path = (d) => new Path2D(d);
  const star = path("M0-10Q2-2 10 0Q2 2 0 10Q-2 2-10 0Q-2-2 0-10Z");

  function paint(ctx, shape, fill, line = 0, ink = plum) {
    if (fill) {
      ctx.fillStyle = fill;
      ctx.fill(shape);
    }
    if (line) {
      ctx.strokeStyle = ink;
      ctx.lineWidth = line;
      ctx.stroke(shape);
    }
  }

  function oval(ctx, x, y, rx, ry, fill) {
    ctx.beginPath();
    ctx.ellipse(x, y, rx, ry, 0, 0, tau);
    ctx.fillStyle = fill;
    ctx.fill();
  }

  function stamp(ctx, shape, x, y, scale, fill, line = 0, angle = 0) {
    ctx.save();
    ctx.translate(x, y);
    ctx.rotate(angle);
    ctx.scale(scale, scale);
    paint(ctx, shape, fill, line);
    ctx.restore();
  }

  const tail = path("M44-11C13-41-22-30-35-6Q-45 13-67 15Q-53 26-36 18Q-43 29-59 34C-26 39-18 19-4 14Q12 8 35 14Z");
  const mane = path("M35-43C-3-49-9-22-17-7Q-26 11-45 7Q-41 21-21 18Q-32 31-46 30Q-35 46-12 36Q-15 44-29 50C4 57 7 26 19 12Q31-2 49-5Z");
  const fringe = path("M-38 4Q-31-22-5-18Q17-24 37-1Q20-8 11 2Q4 16-11 17Q-4 12-5 6Q-20 19-38 4Z");

  function hair(shape, curve, spacing) {
    const stripes = Array.from({ length: 5 }, (_, i) => path(curve((i + 1) * spacing)));
    return (ctx) => {
      paint(ctx, shape, rainbow[0]);
      ctx.save();
      ctx.clip(shape);
      stripes.forEach((stripe, i) => paint(ctx, stripe, null, spacing * 1.16, rainbow[i + 1]));
      ctx.restore();
      paint(ctx, shape, null, 3.5);
    };
  }

  const body = path("M-83 21C-99-3-83-36-59-40C-37-46-21-35 1-37Q28-38 38-65L64-78Q93-57 88-24C100 14 69 50 22 54C-23 59-70 51-83 21Z");
  const rump = path("M-82 15Q-52 48 3 44Q59 43 84 15C69 58 10 62-39 50Q-72 41-82 15Z");
  const gleam = path("M-71-12Q-59-35-30-30");
  const leg = path("M-17-37Q-6-45 15-35Q18-16 10 6Q7 17 18 24Q27 39 17 42H-14Q-24 41-21 29Q-22 16-17 3Q-13-14-17-37Z");
  const hoof = path("M-21 28Q-1 32 18 24Q27 39 17 42H-14Q-24 41-21 28Z");
  const head = path("M-30-22Q-42-41-36-57Q-32-63-26-58Q-14-49-8-37Q27-47 43-16Q48-5 63 2Q76 7 72 21Q68 39 44 39Q30 38 17 32Q1 46-22 31Q-42 18-30-22Z");
  const ear = path("M-33-52Q-25-49-16-34L-27-29Q-34-41-33-52Z");
  const muzzle = path("M41 2Q48-1 63 4Q76 9 70 23Q64 37 47 36Q31 34 28 25Q27 10 41 2Z");
  const visor = path("M-26-24Q6-44 42-25L50-16Q15-28-19-12Z");
  const visorBrim = path("M-19-16Q11-37 58-24Q67-20 60-17Q52-14 35-17Q11-19-10-10Q-16-9-19-16Z");
  const visorGlint = path("M5-23Q23-28 42-24");
  const smile = path("M42 24Q49 29 58 24");
  const horn = path("M-17 20Q-11-8 17-38Q22-42 21-35Q13-3 18 22Q1 28-17 20Z");
  const spiral = path("M5-21Q7-13 16-12M-4-9Q2 2 15 3M-12 6Q-2 17 16 16");
  const hornShade = path("M15-36Q5-6 6 24L20 26Z");

  function drawLeg(ctx, far) {
    paint(ctx, leg, far ? "#c8b3e0" : lilac, 3.5);
    paint(ctx, hoof, far ? "#9379b2" : "#b89bd4", 3.5);
  }

  const art = {
    tail: hair(tail, (y) => `M50 ${-34 + y}C-1 ${-59 + y}-25 ${-39 + y}-39 ${-17 + y}Q-52 ${2 + y}-75 ${-5 + y}`, 7.2),
    mane: hair(mane, (y) => `M46 ${-71 + y}C-2 ${-72 + y}-9 ${-58 + y}-20 ${-33 + y}Q-30 ${-5 + y}-51 ${4 + y}`, 10),
    fringe: hair(fringe, (y) => `M-44 ${-17 + y}Q-21 ${-41 + y}11 ${-28 + y}Q29 ${-25 + y}43 ${-7 + y}`, 6.4),
    farLeg: (ctx) => drawLeg(ctx, true),
    leg: (ctx) => drawLeg(ctx, false),
    body(ctx) {
      paint(ctx, body, lilac);
      paint(ctx, rump, "#dbc3ec");
      paint(ctx, body, null, 3.5);
      paint(ctx, gleam, null, 4, "#fff8ef");
      stamp(ctx, star, -48, 8, 1.2, "#ffda76", 1.5);
      stamp(ctx, star, -31, -2, 0.5, "#ff9dbd");
    },
    head(ctx, shocked) {
      paint(ctx, head, lilac, 3.5);
      paint(ctx, ear, "#ffadc3");
      paint(ctx, muzzle, "#ffe1f1");
      oval(ctx, 22, 16, 9, 5, "#ffadc3");
      oval(ctx, 59, 11, 2.3, 1.7, plum);
      if (shocked) {
        oval(ctx, 24, 0, 10, 12, plum);
        oval(ctx, 24, 0, 7.5, 9.5, "#fff8ef");
        oval(ctx, 28, 0, 3, 5, plum);
        oval(ctx, 52, 26, 6, 5, plum);
      } else {
        oval(ctx, 24, 0, 4, 7, plum);
        oval(ctx, 25, -2, 1.4, 2, "#fff8ef");
        paint(ctx, smile, null, 2.5);
      }
      paint(ctx, visor, "#238b62", 3);
      paint(ctx, visorBrim, "#63dfa4", 3);
      paint(ctx, visorGlint, null, 2, "#c0ffd1");
    },
    horn(ctx) {
      paint(ctx, horn, "#ffe293");
      ctx.save();
      ctx.clip(horn);
      paint(ctx, hornShade, "#ebb34f");
      paint(ctx, spiral, null, 2.5, "#95612e");
      ctx.restore();
      paint(ctx, horn, null, 3.5);
    },
  };

  const chipRing = path("M0-23A23 23 0 1 1 0 23A23 23 0 1 1 0-23Z");
  art.chip = (ctx) => {
    oval(ctx, 0, 4, 33, 32, plum);
    oval(ctx, 0, 0, 31, 31, "#ffb945");
    ctx.save();
    ctx.setLineDash([6, 5]);
    paint(ctx, chipRing, null, 2.2, "#fff6b1");
    ctx.restore();
    stamp(ctx, star, 0, 0, 1.48, "#fff6b1", 1.7);
  };

  function soundboard() {
    let context, output;
    const voices = new Set();

    function ready() {
      // The page declares a global lexical binding, not window.audio.
      const shared = typeof audio === "undefined" ? null : audio;
      if (shared?.state !== "running") return false;
      if (!output) {
        context = shared;
        output = context.createGain();
        output.gain.value = 0.48;
        output.connect(context.destination);
      }
      return true;
    }

    function play(source, start, length, level, filter) {
      const env = context.createGain();
      env.gain.setValueAtTime(0.001, start);
      env.gain.linearRampToValueAtTime(level, start + 0.008);
      env.gain.exponentialRampToValueAtTime(0.001, start + length);
      if (filter) source.connect(filter).connect(env);
      else source.connect(env);
      env.connect(output);
      voices.add(source);
      source.onended = () => {
        source.disconnect();
        filter?.disconnect();
        env.disconnect();
        voices.delete(source);
      };
      source.start(start);
      source.stop(start + length);
    }

    function tone(start, length, type, from, to, level, middle) {
      const osc = context.createOscillator();
      osc.type = type;
      osc.frequency.setValueAtTime(from, start);
      if (middle) osc.frequency.exponentialRampToValueAtTime(middle, start + length * 0.28);
      osc.frequency.exponentialRampToValueAtTime(to, start + length);
      play(osc, start, length, level);
    }

    return {
      click() {
        if (ready()) tone(context.currentTime, 0.15, "triangle", 850, 185, 0.16);
      },
      blast() {
        if (!ready()) return;
        const t = context.currentTime;
        const noise = context.createBuffer(1, Math.ceil(context.sampleRate * 0.55), context.sampleRate);
        const samples = noise.getChannelData(0);
        for (let i = 0; i < samples.length; i++) samples[i] = rand(-1, 1);
        const source = context.createBufferSource();
        source.buffer = noise;
        const filter = context.createBiquadFilter();
        filter.type = "lowpass";
        filter.frequency.setValueAtTime(5100, t);
        filter.frequency.exponentialRampToValueAtTime(105, t + 0.42);
        play(source, t, 0.54, 0.75, filter);
        tone(t, 0.5, "sine", 125, 37, 0.85);
        tone(t + 0.06, 0.33, "triangle", 360, 1250, 0.23);
      },
      bounce(strength) {
        if (!ready()) return;
        const pitch = rand(120, 235);
        tone(context.currentTime, 0.18, "triangle", pitch, pitch * 0.7, 0.32 * strength, pitch * 2.5);
      },
      stop() {
        output?.disconnect();
        for (const voice of voices) voice.stop();
      },
    };
  }

  // Convex silhouettes keep long pieces from sinking into the floor as they turn.
  const legHull = [[-17, -36], [15, -36], [24, 34], [18, 43], [-18, 43], [-23, 34]];
  const hulls = {
    leg: legHull, farLeg: legHull,
    tail: [[-65, 15], [-38, -12], [-18, -27], [6, -29], [30, -22], [44, -11], [35, 14], [-32, 35], [-59, 34]],
    body: [[-90, 4], [-84, -22], [-60, -42], [20, -43], [64, -78], [82, -56], [93, -3], [79, 26], [50, 47], [18, 55], [-30, 54], [-68, 40]],
    mane: [[-45, 7], [-18, -12], [-7, -34], [11, -44], [35, -43], [49, -5], [23, 13], [2, 47], [-29, 51], [-46, 31]],
    fringe: [[-38, 4], [-20, -17], [13, -19], [37, -1], [10, 12], [-11, 17], [-27, 13]],
    head: [[-39, -40], [-36, -57], [-26, -60], [-8, -37], [17, -38], [42, -23], [49, -5], [71, 6], [73, 19], [61, 35], [43, 39], [-2, 38], [-30, 25], [-35, 9]],
    horn: [[-17, 20], [-7, -6], [7, -29], [21, -39], [17, -3], [18, 22], [2, 25]],
    chip: Array.from({ length: 12 }, (_, i) => [33 * Math.cos(i * tau / 12), 4 + 32 * Math.sin(i * tau / 12)]),
  };

  const duration = 9;
  const pressAt = 2.08;
  const blastAt = 2.65;
  const floor = 612;
  const gravity = 900;
  const step = 1 / 120;
  let stopCurrent;

  window.unicornBust = function unicornBust(name) {
    stopCurrent?.();

    const overlay = document.createElement("div");
    overlay.style.cssText = `
      position:fixed; inset:0; z-index:2147483647; overflow:hidden; isolation:isolate;
      pointer-events:none; background:#120a22; font-family:"Trebuchet MS","Segoe UI",system-ui,sans-serif;
    `;
    const stage = document.createElement("div");
    stage.style.cssText = `
      position:absolute; inset:-3%; background:
      radial-gradient(ellipse at 50% 48%, transparent 15%, #120a22 85%),
      repeating-conic-gradient(from -7deg at 50% 66%, #4b2556 0 14deg, #391f4c 14deg 28deg);
    `;
    const canvas = document.createElement("canvas");
    canvas.style.cssText = "position:absolute; inset:0; width:100%; height:100%";
    canvas.setAttribute("aria-hidden", "true");
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const flash = document.createElement("div");
    flash.style.cssText = "position:absolute; inset:0; background:#fff2da; opacity:0";
    const banner = document.createElement("div");
    banner.textContent = "♦   POKER NIGHT   /   KNOCKOUT   ♦";
    banner.setAttribute("aria-hidden", "true");
    banner.style.cssText = `
      position:absolute; left:50%; top:4vh; translate:-50%; white-space:pre;
      color:#ffd98d; background:#21112e; border:.16vh solid #a96f95; border-radius:99em;
      padding:1vh 2.3vh; font-size:1.65vmin; font-weight:900; letter-spacing:.24em;
    `;
    const live = document.createElement("div");
    live.setAttribute("aria-live", "assertive");
    live.setAttribute("aria-atomic", "true");
    const caption = document.createElement("h2");
    const label = `${name} is out!`;
    const textScale = clamp(Math.sqrt(26 / label.length), 0.42, 1);
    caption.style.cssText = `
      position:absolute; top:13vh; left:6%; right:6%; margin:0; text-align:center;
      font-size:calc(min(11vh, 12vw) * ${textScale}); line-height:1; font-weight:900;
      letter-spacing:.02em; color:#fff; text-transform:uppercase; overflow-wrap:anywhere;
      text-shadow:0 .6vh #120a22, 0 0 2vh #ff2d6f, 0 0 5vh #c56bff;
    `;
    live.append(caption);
    overlay.append(stage, canvas, flash, banner, live);
    (document.fullscreenElement || document.body || document.documentElement).append(overlay);

    const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const sound = soundboard();
    let raf, timer, width = 0, unit = 1, size = 1, dpr = 0;
    let last = 0, carry = 0, pressed = false, exploded = false, lastBounce = -1;
    let pieces = [], particles = [];
    const splats = [];
    let floorGradient;
    const start = performance.now();

    function stop() {
      cancelAnimationFrame(raf);
      clearTimeout(timer);
      sound.stop();
      overlay.remove();
      stopCurrent = undefined;
    }

    function resize() {
      const ratio = window.devicePixelRatio || 1;
      const w = Math.round(overlay.clientWidth * ratio);
      const h = Math.round(overlay.clientHeight * ratio);
      if (!w || !h || (canvas.width === w && canvas.height === h && dpr === ratio)) return;
      const oldWidth = width;
      canvas.width = w;
      canvas.height = h;
      unit = h / 720;
      dpr = ratio;
      width = w / unit;
      size = clamp(width / 1020, 0.59, 1.26);
      if (oldWidth && exploded) {
        for (const item of [...pieces, ...particles, ...splats]) item.x *= width / oldWidth;
      }
      ctx.setTransform(unit, 0, 0, unit, 0, 0);
      ctx.lineJoin = ctx.lineCap = "round";
      floorGradient = ctx.createLinearGradient(0, floor, 0, 720);
      floorGradient.addColorStop(0, "#332146");
      floorGradient.addColorStop(1, "#130b21");
    }

    const mark = () => width * 0.405;
    const buttonX = () => mark() + 132 * size;
    const buttonY = () => floor - 51 * size;

    function pose(t) {
      const run = ramp(t, 0, 1.43);
      const stride = Math.sin(t * 18) * (1 - ease(ramp(t, 1.17, 1.43)));
      const reach = ease(ramp(t, 1.55, pressAt));
      const recoil = ease(ramp(t, pressAt + 0.18, blastAt));
      const jit = t < pressAt ? 0 : Math.sin(t * 64) * 2.3 * recoil;
      const x = mark() - (mark() + 160 * size) * (1 - run) ** 1.16 - recoil * 12 * size;
      const y = floor - (107 + Math.abs(stride) * 28 - reach * 3 + recoil * 10) * size + jit;
      const legPart = (kind, lx, ly, a) => [kind, lx - 35 * Math.sin(a), ly + 35 * Math.cos(a), a];
      return {
        x, y,
        parts: [
          ["tail", -96, -5, stride * 0.21 + recoil * 0.3],
          legPart("farLeg", -49, 27, stride * 0.58),
          legPart("farLeg", 45, 28, -stride * 0.62),
          legPart("leg", -63, 27, -stride * 0.65 - recoil * 0.2),
          ["body", 0, 0, 0],
          ["mane", 31, -55, stride * 0.1],
          ["horn", 104 + recoil * 6, -133 + reach * 8 - recoil * 11, 0.05 + recoil * 0.18],
          ["head", 78 + recoil * 5, -102 + reach * 8 - recoil * 10, 0.08 + reach * 0.14 - recoil * 0.39],
          ["fringe", 69 + recoil * 4, -132 + reach * 8 - recoil * 10, 0.1],
          legPart("leg", 55, 30, stride * 0.66 - 1.46 * reach + recoil * 0.99),
        ],
      };
    }

    function drawPart(kind, x, y, a, s, shocked) {
      ctx.save();
      ctx.translate(x, y);
      ctx.rotate(a);
      ctx.scale(s, s);
      art[kind](ctx, shocked);
      ctx.restore();
    }

    function drawFloor(t) {
      ctx.fillStyle = floorGradient;
      ctx.fillRect(-40, floor, width + 80, 120);
      ctx.fillStyle = "#b06c9a";
      ctx.fillRect(-40, floor, width + 80, 2);
      ctx.strokeStyle = "#574165";
      ctx.lineWidth = 1.1;
      ctx.beginPath();
      for (let i = -8; i <= 8; i++) {
        ctx.moveTo(width * (0.5 + i * 0.071), floor + 2);
        ctx.lineTo(width * (0.5 + i * 0.165), 735);
      }
      for (const y of [625, 647, 688]) {
        ctx.moveTo(-40, y);
        ctx.lineTo(width + 40, y);
      }
      ctx.stroke();
      for (let i = 0; i < 16; i++) {
        const x = width * ((i * 0.618 + 0.06) % 1);
        const y = 97 + (i * 101 % 466);
        ctx.globalAlpha = 0.24 + 0.19 * Math.sin(t * 2.6 + i);
        stamp(ctx, star, x, y, 0.32 + (i % 3) * 0.27, rainbow[i % rainbow.length]);
      }
      ctx.globalAlpha = 1;
    }

    function drawButton(t) {
      ctx.save();
      ctx.translate(buttonX(), floor);
      ctx.scale(size, size);
      const pushed = ease(ramp(t, pressAt - 0.03, pressAt + 0.09));
      const hot = t >= pressAt;
      oval(ctx, 0, 4, 67, 12, "#190e27");
      oval(ctx, 0, -11, 60, 15, "#77528e");
      oval(ctx, 0, -18, 60, 12, "#b88cd3");
      oval(ctx, 0, -23, 44, 11, "#392643");
      oval(ctx, 0, -30 + pushed * 7, 40, 12, hot ? "#ff567c" : "#bc285c");
      oval(ctx, 0, -34 + pushed * 7, 36, 10, hot ? "#ff94a9" : "#ff638e");
      ctx.save();
      ctx.translate(0, -70 + pushed * 10 + (hot ? 0 : Math.sin(t * 6) * 5));
      ctx.rotate(Math.sin(t * 3.1) * 0.12);
      ctx.scale(0.88, 0.76);
      art.chip(ctx);
      ctx.restore();

      ctx.translate(114, -117);
      ctx.rotate(-0.12);
      ctx.fillStyle = hot ? "#ff7593" : "#ffe28c";
      ctx.beginPath();
      ctx.roundRect(-75, -19, 150, 38, 10);
      ctx.fill();
      ctx.beginPath();
      ctx.moveTo(-58, 16);
      ctx.lineTo(-89, 38);
      ctx.lineTo(-28, 17);
      ctx.fill();
      ctx.fillStyle = plum;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.font = '900 21px "Trebuchet MS", system-ui, sans-serif';
      ctx.fillText(hot ? "UH-OH!" : "FREE CHIP", 0, 1);
      ctx.restore();
    }

    function splat(x, y, radius, color, at) {
      const shape = new Path2D();
      const lobes = Array.from({ length: 18 }, (_, i) => {
        const a = i * tau / 18;
        const r = i % 2 ? rand(0.22, 0.67) : rand(0.64, 1.2);
        return [Math.cos(a) * r, Math.sin(a) * r];
      });
      lobes.forEach(([lx, ly], i) => {
        const [nx, ny] = lobes[(i + 1) % lobes.length];
        const mx = (lx + nx) * 0.5, my = (ly + ny) * 0.5;
        if (i === 0) shape.moveTo(mx, my);
        else shape.quadraticCurveTo(lx, ly, mx, my);
      });
      shape.quadraticCurveTo(...lobes[0], (lobes[0][0] + lobes[1][0]) * 0.5, (lobes[0][1] + lobes[1][1]) * 0.5);
      shape.closePath();
      for (let i = 0; i < 8; i++) {
        const a = rand(0, tau), r = rand(0.85, 1.52), dot = rand(0.027, 0.09);
        const dx = Math.cos(a) * r, dy = Math.sin(a) * r;
        shape.moveTo(dx + dot, dy);
        shape.arc(dx, dy, dot, 0, tau);
      }
      splats.push({ x, y, radius, color, shape, at });
    }

    function explode() {
      const { x, y, parts } = pose(blastAt);
      const kicks = [
        // Horizontal velocity, vertical velocity, spin, shadow width.
        [-570, -565, -6.3, 55], [-420, -330, 11, 23], [260, -290, -12, 23],
        [-740, -380, -9, 23], [-100, -460, -4, 91], [-345, -690, 7, 42],
        [635, -805, -13, 20], [495, -555, 6.5, 49], [280, -730, 12, 38],
        [740, -320, 10, 23], [540, -711, -11, 32],
      ];
      pieces = [...parts, ["chip", (buttonX() - x) / size, (buttonY() - 14 * size - y) / size, 0]]
        .map(([kind, lx, ly, a], i) => {
          const [vx, vy, spin, shadow] = kicks[i];
          return {
            kind, x: x + lx * size, y: y + ly * size, a, size,
            shadow: shadow * size, bottom: 0,
            vx: vx * rand(0.9, 1.1), vy: vy * rand(0.94, 1.06), spin,
            resting: false, marked: false, color: rainbow[i % rainbow.length],
          };
        });
      particles = Array.from({ length: 192 }, (_, i) => {
        const a = rand(0, tau), v = rand(160, 1020);
        return {
          x: x + rand(-53, 90) * size, y: y - rand(-22, 78) * size,
          vx: Math.cos(a) * v, vy: Math.sin(a) * v * 0.76 - 185,
          a, spin: rand(-15, 15), life: rand(0.8, 3.1),
          r: rand(2, 8), color: rainbow[i % rainbow.length], star: i % 6 === 0,
        };
      });
      const decals = [
        [0.06, 0.33, 82], [0.88, 0.41, 105], [0.71, 0.72, 55], [0.21, 0.58, 57],
        [0.98, 0.67, 76], [0.10, 0.76, 55], [0.76, 0.12, 42], [0.24, 0.16, 35],
      ];
      decals.forEach(([sx, sy, r], i) => splat(width * sx, 720 * sy, r * size, rainbow[i % 6], 0.15 + i * 0.044));
      caption.textContent = label;
      sound.blast();
    }

    function physics(dt, age) {
      for (const p of pieces) {
        if (p.resting) continue;
        p.vy += gravity * dt;
        p.x += p.vx * dt;
        p.y += p.vy * dt;
        p.a += p.spin * dt;
        const c = Math.cos(p.a) * p.size, s = Math.sin(p.a) * p.size;
        let lo = 0, hi = 0, bottom = 0, toe = 0;
        for (const [x, y] of hulls[p.kind]) {
          const px = c * x - s * y, py = s * x + c * y;
          lo = Math.min(lo, px);
          hi = Math.max(hi, px);
          if (py > bottom) {
            bottom = py;
            toe = px;
          }
        }
        p.bottom = bottom;
        if (p.x + lo < 0 || p.x + hi > width) {
          const left = p.x + lo < 0;
          p.x = left ? -lo : width - hi;
          p.vx = (left ? 1 : -1) * Math.abs(p.vx) * 0.65;
          p.spin = p.spin * 0.74 + p.vx * 0.007;
        }
        if (p.y + bottom < floor) continue;
        p.y = floor - bottom;
        const impact = Math.max(0, p.vy);
        if (impact > 57) {
          p.vy = -0.49 * impact;
          p.vx *= 0.70;
          p.spin = 0.61 * p.spin + p.vx * 0.009 - clamp(toe / p.shadow, -1, 1) * impact * 0.005;
          if (!p.marked) {
            splat(p.x, floor + 4, rand(14, 27) * p.size, p.color, age);
            p.marked = true;
          }
          if (impact > 90 && age - lastBounce > 0.11) {
            sound.bounce(clamp(impact / 600, 0.16, 1));
            lastBounce = age;
          }
        } else {
          p.vy = 0;
          p.vx *= 0.95;
          p.spin *= 0.94;
          if (Math.abs(p.vx) < 5 && Math.abs(p.spin) < 0.10) p.resting = true;
        }
      }
      for (const p of particles) {
        p.vx *= 1 - dt * 0.84;
        p.vy += 470 * dt;
        p.x += p.vx * dt;
        p.y += p.vy * dt;
        p.a += p.spin * dt;
        if (p.y > floor + 4 && p.vy > 0) {
          p.y = floor + 4;
          p.vy *= -0.31;
          p.vx *= 0.55;
        }
      }
    }

    const burst = new Path2D();
    for (let i = 0; i < 36; i++) {
      const a = i * tau / 36;
      const r = i % 2 ? 0.54 : (i % 4 === 0 ? 1.3 : 1);
      const x = Math.cos(a) * r, y = Math.sin(a) * r;
      if (i === 0) burst.moveTo(x, y);
      else burst.lineTo(x, y);
    }
    burst.closePath();

    function aftermath(age) {
      for (const s of splats) {
        if (age < s.at) continue;
        const p = ramp(age, s.at, s.at + 0.16);
        ctx.globalAlpha = 0.76;
        stamp(ctx, s.shape, s.x, s.y, s.radius * (0.29 + 0.71 * ease(p)), s.color);
      }
      ctx.globalAlpha = 1;
      for (const p of pieces) {
        const shadow = 1 - clamp((floor - p.y - p.bottom) / 320);
        if (shadow) oval(ctx, p.x, floor + 4, p.shadow * (0.65 + 0.25 * shadow), 3 + shadow * 3, `rgba(18,10,34,${shadow * 0.53})`);
      }
      for (const p of pieces) drawPart(p.kind, p.x, p.y, p.a, p.size, true);
      for (const p of particles) {
        if (age >= p.life) continue;
        ctx.globalAlpha = 1 - ramp(age, p.life - 0.5, p.life);
        if (p.star) {
          stamp(ctx, star, p.x, p.y, p.r * 0.15, p.color, 0, p.a);
        } else {
          ctx.save();
          ctx.translate(p.x, p.y);
          ctx.rotate(p.a);
          ctx.fillStyle = p.color;
          ctx.fillRect(-p.r, -p.r * 0.28, p.r * 2, p.r * 0.56);
          ctx.restore();
        }
      }
      if (age < 0.45) {
        const x = mark() + 65 * size, y = floor - 147 * size;
        ctx.globalAlpha = 1 - ramp(age, 0.08, 0.32);
        stamp(ctx, burst, x, y, 38 + age * 880, "#ffb46c", 0, age * 0.6);
        stamp(ctx, burst, x, y, 27 + age * 610, "#fff8cf", 0, age * 0.6);
        ctx.globalAlpha = (1 - age / 0.45) * 0.72;
        for (let i = 0; i < rainbow.length; i++) {
          ctx.beginPath();
          ctx.arc(x, y, 22 + age * 1050 + i * 4, 0, tau);
          ctx.strokeStyle = rainbow[i];
          ctx.lineWidth = 4;
          ctx.stroke();
        }
      }
      ctx.globalAlpha = 1;
    }

    function frame(now) {
      const t = Math.max(0, (now - start) / 1000);
      if (t >= duration) return stop();
      resize();
      if (t >= pressAt && !pressed) {
        pressed = true;
        if (t < blastAt) sound.click();
      }
      const age = t - blastAt;
      if (age >= 0 && !exploded) {
        exploded = true;
        explode();
      }
      if (exploded) {
        // Small, fixed steps keep collisions consistent across refresh rates.
        carry += Math.min(0.1, t - Math.max(last, blastAt));
        while (carry >= step) {
          carry -= step;
          physics(step, age - carry);
        }
      }
      last = t;

      ctx.clearRect(0, 0, width, 720);
      ctx.save();
      const shake = !exploded || reducedMotion ? 0 : 16 * Math.max(0, 1 - age / 0.59) ** 2;
      const sx = Math.sin(age * 96) * shake, sy = Math.cos(age * 75) * shake * 0.66;
      ctx.translate(sx, sy);
      stage.style.transform = shake ? `translate(${sx * unit / dpr}px,${sy * unit / dpr}px)` : "";
      drawFloor(t);
      if (!exploded) {
        const { x, y, parts } = pose(t);
        drawButton(t);
        oval(ctx, x, floor + 3, 100 * size, 11 * size, "#1b102a");
        for (const [kind, lx, ly, a] of parts) drawPart(kind, x + lx * size, y + ly * size, a, size, pressed);
      } else {
        aftermath(age);
        flash.style.opacity = (reducedMotion ? 0.18 : 0.66) * (1 - ramp(age, 0, 0.15));
        const pop = reducedMotion ? 1 : 1 + 0.3 * Math.sin(19 * age) * Math.exp(-7 * age);
        caption.style.transform = `scale(${pop})`;
        caption.style.opacity = ramp(age, 0, 0.17);
      }
      ctx.restore();
      overlay.style.opacity = ease(ramp(t, 0, 0.2)) * (1 - ease(ramp(t, 8.38, duration)));
      raf = requestAnimationFrame(frame);
    }

    stopCurrent = stop;
    timer = setTimeout(stop, duration * 1000);
    raf = requestAnimationFrame(frame);
  };

  if (location.hash === "#out") {
    const preview = () => window.unicornBust("Someone");
    if (document.readyState === "complete") preview();
    else window.addEventListener("load", preview, { once: true });
  }
})();
