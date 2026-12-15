<script lang="ts">
  export let animate: boolean

  const arriving = animate
  const keyhole = 'M180 14a89 89 0 0 1 41 168l27 67q4 10-7 10H119q-11 0-7-10l27-67A89 89 0 0 1 180 14Z'
</script>

<svg class="opening-scene" class:arriving viewBox="0 0 360 276" fill="none" aria-hidden="true" focusable="false">
  <defs>
    <clipPath id="sesame-opening"><path d={keyhole} /></clipPath>
    <path id="fir" d="M0 0l-5 15 3-1-7 13 5-2-9 16 6-2-9 15 15-3v7h2v-7l15 3-9-15 6 2-9-16 5 2-7-13 3 1Z" />
    <path id="spark" d="M0-8Q1-1 6 0 1 1 0 8-1 1-6 0-1-1 0-8" />
    <path id="leaf" d="M0 0Q-16-16-3-39 11-17 0 0Z" />
    <path id="sprig" d="M0 0Q-15-9-8-28 6-14 0 0Z" />
  </defs>

  <g class="keyhole">
    <g clip-path="url(#sesame-opening)">
      <rect width="360" height="276" fill="#16392f" />
      <g class="day">
        <path fill="#f7cf71" d="M86 10h188v145H86z" />
        <path fill="#ffe2a0" d="M86 86q48-19 112-5t76-6v74H86Z" />
        <g class="orb">
          <circle cx="191" cy="78" r="26" fill="#fff5cf" />
          <path stroke="#fff1bc" stroke-width="1.8" stroke-linecap="round" d="M191 44V31m-12 15-3-9m-8 16-9-10m1 19-9-4m72 8 13-5m-20-6 6-7m-17 0 4-10" />
        </g>
        <path class="clouds" fill="#ffefc0" d="M86 89h24q5-6 12-4 8-10 18 0 7 0 10 4h15l-7 2H86Zm121 7h15q5-8 11-6 6-7 15 1 9-1 11 5h14v2h-66Zm-87-33h8q6-7 12 0h8l-3 2h-25Z" />
        <path class="birds" stroke="#375741" stroke-width="1.8" stroke-linecap="round" d="M133 75q6-1 9 3 2-5 8-6m-2-14q5 1 7 4 2-4 6-4m62 17q4-1 6 2 0-3 4-5" />
      </g>
      <g class="night">
        <path fill="#1c3938" d="M86 10h188v145H86z" />
        <path fill="#2c514a" d="M86 97q47-20 102-8t86-16v80H86Z" />
        <path class="orb" fill="#ffebae" d="M203 46a27 27 0 1 0 21 41q-18 7-29-8-10-17 8-33" />
        <g class="stars" fill="#ffe5a0">
          <use href="#spark" transform="translate(145 65) scale(.8)" />
          <use href="#spark" transform="translate(227 61) scale(.7)" />
          <use href="#spark" transform="translate(176 36) scale(.58)" />
          <path stroke="#fff0bd" stroke-width="2.5" stroke-linecap="round" d="M126 54h.1M158 44h.1M162 78h.1M135 82h.1M192 30h.1M209 69h.1M217 42h.1M235 74h.1M161 57h.1M110 85h.1M246 93h.1" />
        </g>
        <path class="clouds" fill="#658475" d="M98 96h22q7-7 16-4 4-5 13 2l16 2-3 1H98Zm123-8h11q6-8 12-3l11 3Z" />
      </g>
      <g class="peaks">
        <path fill="var(--ridge)" d="m87 112 27-16 15 11 14-7 12 7 14-13 27 21 20-13 8 5 20-13 28 11v70H87Z" />
        <path fill="var(--rock)" d="m94 127 32-19 10 6 33-20-16 21 5-2-10 16 42 3 26-30-6 15 34-23-15 24 30-7 11 6v52H94Z" />
        <path fill="var(--snow)" d="m147 108 22-14 21 16-17-7 2 5-10-7-5 6-1-3Zm79-2 18-12 14 6-11-1 1 3-6-3-6 6 1-4Z" />
      </g>
      <g class="hills">
        <path fill="#68866a" d="M87 116q24 0 69 14l30-9 26 3 34-9 27-11v84H87Z" />
        <path fill="#406650" d="M82 112q57 10 99 30 55-23 96-20v84H82Z" />
        <path fill="var(--meadow)" d="M96 167q62-39 166-14v55H96Z" />
        <path fill="#608153" d="M104 165q104-11 171 19v70H98Z" />
        <path stroke="var(--snow)" stroke-width="1.3" stroke-linecap="round" d="m148 151 14-3m-12 6 7-1m53-6 8 2m-13-1 4 1" />
      </g>
      <g class="valley">
        <path fill="#345c42" d="M83 146q67 10 86 37l-21 25-63 7Zm190-7q-48 21-74 39l12 24 58-19Z" />
        <path fill="#264934" d="M110 210q100-14 148-36v95H104Z" />
        <path fill="#183d30" d="M93 184q56 7 64 42l-16 39H90Zm123 21 50-16v78h-39l-29-33Z" />
        <g class="river">
          <path fill="#f5c85f" d="M181 143c-19 8 40 9 11 17-52 10-11 10 10 19 39 18-68 22-41 38 14 9 53 12 38 47h-62c29-25 46-15 13-34-50-31 86-37 39-48-29-8-50-16-3-24 32-5-27-7-5-15Z" />
          <path fill="#ffe8a4" d="M193 181c47 14-74 18-46 43-13-20 102-28 46-43Zm-33 42q35 16 11 30l-12 11h-19c23-20 55-17 20-41Zm5-54q-4-5 19-9-18 4-19 9Z" />
          <path stroke="#fff3c3" stroke-width="1.6" stroke-linecap="round" d="M180 232q15 7 8 17m-11-48 14-4m-29 12 6-3" />
        </g>
        <g transform="translate(202 149)">
          <path fill="#f4d791" d="M0 7 8 0l8 7v9H0Z" />
          <path fill="#9d7642" d="M16 7h10v9H16Z" />
          <path fill="#2a4a39" d="M-3 8 8-2h10l11 10H15L8 2 1 8Zm8 8V9h5v7Z" />
          <path stroke="#fff1ba" stroke-width="2.5" d="M19 11v3m4-3v3" />
        </g>
      </g>
      <g class="trees">
        <g fill="#244c37">
          <use href="#fir" transform="translate(110 86) scale(1.35)" />
          <use href="#fir" transform="translate(135 113) scale(.82)" />
          <use href="#fir" transform="translate(150 134) scale(.49)" />
          <use href="#fir" transform="translate(236 101) scale(1.1)" />
          <use href="#fir" transform="translate(222 122) scale(.55)" />
        </g>
        <g fill="#123329">
          <use href="#fir" transform="translate(249 83) scale(1.52)" />
          <use href="#fir" transform="translate(231 129) scale(.93)" />
          <use href="#fir" transform="translate(121 111) scale(1.37)" />
          <use href="#fir" transform="translate(141 144) scale(.77)" />
          <path d="M86 158q49 18 74 40l-27 4H86Zm189-2q-50 13-68 36l41-2h28Z" />
        </g>
        <path stroke="#82a473" stroke-width="1.7" stroke-linecap="round" d="m134 187 4 5m1-5 2 3m7 4 3 2m55 19 3-5m0 7 5-6m2 14 3-2m-18 2 2-3m-71 11-4-3m11 9-1-4m84 10 5-6" />
      </g>
    </g>
    <path stroke="#ba8d39" stroke-width="2.5" d={keyhole} />
    <path class="rim" stroke="#ffdf88" stroke-linecap="round" stroke-width="2" pathLength="100" d={keyhole} />
  </g>

  <g class="branch left">
    <path class="stem" stroke="var(--foliage)" stroke-width="2.2" stroke-linecap="round" d="M104 255Q53 223 51 149m48 102q-15-21-9-39m-20 8-29-21" />
    <g fill="var(--foliage)">
      <use href="#leaf" transform="translate(51 160) rotate(-4) scale(1.2)" />
      <use href="#leaf" transform="translate(61 198) rotate(-45) scale(1.15)" />
      <use href="#leaf" transform="translate(86 236) rotate(-60)" />
      <use href="#leaf" transform="translate(87 227) rotate(16) scale(.95)" />
    </g>
    <g fill="#85a671">
      <use href="#leaf" transform="translate(54 178) rotate(37)" />
      <use href="#leaf" transform="translate(69 211) rotate(26) scale(1.04)" />
      <use href="#sprig" transform="translate(98 248) rotate(50)" />
      <use href="#sprig" transform="translate(90 242) rotate(-85) scale(1.2)" />
    </g>
    <path stroke="#a9bf85" stroke-linecap="round" stroke-width="1.3" d="m51 156-2-28m9 66-20-17m43 57-18-10m24 1 6-21" />
  </g>
  <g class="branch right">
    <path class="stem" stroke="var(--foliage)" stroke-width="2.2" stroke-linecap="round" d="M257 255q49-39 49-116m-31 97q-3-28-15-42m30 18 33-24" />
    <g fill="var(--foliage)">
      <use href="#leaf" transform="translate(305 151) rotate(14) scale(1.2)" />
      <use href="#leaf" transform="translate(297 193) rotate(-19) scale(1.2)" />
      <use href="#leaf" transform="translate(274 229) rotate(-24) scale(1.05)" />
      <use href="#leaf" transform="translate(277 238) rotate(68) scale(1.17)" />
    </g>
    <g fill="#85a671">
      <use href="#leaf" transform="translate(302 173) rotate(48) scale(1.15)" />
      <use href="#leaf" transform="translate(292 209) rotate(65)" />
      <use href="#sprig" transform="translate(282 223) rotate(5) scale(1.14)" />
      <use href="#sprig" transform="translate(263 250) rotate(119) scale(1.22)" />
    </g>
    <path stroke="#a9bf85" stroke-linecap="round" stroke-width="1.3" d="m306 147 5-25m-15 67-10-23m-13 59-13-22m21 33 23-11" />
  </g>
  <g class="seeds" fill="#d7a53d">
    <circle cx="41" cy="198" r="5" /><circle cx="32" cy="190" r="3" />
    <circle cx="322" cy="189" r="5" /><circle cx="330" cy="181" r="3" />
    <use href="#spark" transform="translate(76 85) scale(1.35)" />
    <use href="#spark" transform="translate(276 62) scale(1.12)" />
    <use href="#spark" transform="translate(288 102) scale(.75)" />
  </g>
</svg>

<style>
  svg {
    display: block;
    width: 100%;
    pointer-events: none;
    --ridge: #b6b989;
    --rock: #8c9f79;
    --snow: #fff0bc;
    --meadow: #a4b86e;
    --foliage: #406849;
  }
  :global(html[data-theme="dark"]) svg {
    --ridge: #718877;
    --rock: #526e64;
    --snow: #b4cab0;
    --meadow: #81975c;
    --foliage: #628a62;
  }
  .night, .rim, :global(html[data-theme="dark"]) .day { display: none; }
  :global(html[data-theme="dark"]) .night { display: inline; }
  @media (prefers-reduced-motion: no-preference) {
    .arriving .keyhole {
      transform-origin: 180px 137px;
      animation: open-keyhole var(--t-slow) var(--ease-out) backwards;
    }
    .arriving .rim {
      display: inline;
      stroke-dasharray: 100;
      animation: trace var(--t-slow) var(--ease-inout) both;
    }
    .arriving .orb { animation: sunrise var(--t-slow) var(--ease-out) backwards; }
    .arriving .clouds { animation: drift var(--t-slow) var(--ease-out) backwards; }
    .arriving .peaks { animation: rise var(--t-mid) var(--ease-out) backwards; }
    .arriving .hills, .arriving .valley, .arriving .trees { animation: rise var(--t-slow) var(--ease-out) backwards; }
    .arriving .river { animation: follow-river var(--t-slow) var(--ease-inout) backwards; }
    .arriving .branch { animation: unfurl var(--t-slow) var(--ease-out) backwards; }
    .arriving .left { transform-origin: 104px 255px; animation-delay: calc(var(--t-fast) / 2); }
    .arriving .right { transform-origin: 257px 255px; animation-delay: var(--t-fast); --sway: -12deg; }
    .arriving .seeds, .arriving .stars, .arriving .birds {
      animation: appear var(--t-mid) var(--ease-out) var(--t-mid) backwards;
    }
    .arriving .birds { animation-name: glide; animation-duration: calc(2 * var(--t-mid)); }
  }
  @keyframes open-keyhole { from { opacity: .55; transform: scale(.9); } }
  @keyframes trace {
    from { stroke-dashoffset: 100; }
    65% { opacity: 1; }
    to { stroke-dashoffset: 0; opacity: 0; }
  }
  @keyframes sunrise { from { transform: translateY(58px); } }
  @keyframes drift { from { transform: translateX(-16px); } }
  @keyframes rise { from { transform: translateY(10px); } }
  @keyframes follow-river {
    from { clip-path: inset(100% 0 0); }
    to { clip-path: inset(0); }
  }
  @keyframes unfurl {
    from { opacity: 0; transform: rotate(var(--sway, 12deg)) scale(.72, .46); }
    68% { opacity: 1; transform: rotate(0) scale(1, 1.015); }
  }
  @keyframes appear { from { opacity: 0; } }
  @keyframes glide { from { opacity: 0; transform: translate(-10px, 5px); } }
</style>
