/** One pencil line around a frame, the way photo editors mark their picks on a contact sheet. */
const PENCIL_LINE = "M-2 2C25-3 70 1 101-2C104 30 99 68 102 101C70 105 28 99-1 103C-4 70 2 34-1-5";

export function PencilMark(props: { x?: number; y?: number; width?: number; height?: number }) {
  return (
    <svg className="mark" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true" {...props}>
      <path d={PENCIL_LINE} />
    </svg>
  );
}

const FRAME_W = 96;
const FRAME_H = 64;
const PITCH = 104;
const STRIP_H = 96;
const PER_STRIP = 5;

/** What each frame shows, back to front, as paths in a 96 x 64 box. */
const SCENES = [
  // Sun over the sea
  ["M58 34a10 10 0 1 1 20 0z", "M0 34H96V64H0z"],
  // Mountains
  ["M0 44L22 18L40 38L58 12L96 48V64H0z", "M0 56L30 38L52 54L74 42L96 56V64H0z"],
  // Portrait
  ["M0 0H30V64H0z", "M48 14a11 12 0 1 1 0 24a11 12 0 1 1 0-24zM24 64C25 48 36 43 48 43S71 48 72 64z"],
  // City
  ["M0 30H14V20H28V36H60V14H74V28H96V64H0z", "M0 48H20V38H34V52H46V26H56V52H78V40H96V64H0z"],
  // Road to the horizon
  ["M0 28H96V64H0z", "M46 28H50L72 64H24z"],
  // Sail
  ["M0 46H96V64H0z", "M46 8V42H22zM50 16L68 42H50zM18 45H74L66 53H26z"],
  // Lone tree
  ["M0 50C30 40 64 42 96 52V64H0z", "M62 12a14 14 0 1 1-2 28V49H56V40a14 14 0 0 1 6-28z"],
  // Moon over dunes
  ["M70 10a7 7 0 1 1 0 14a7 7 0 1 1 0-14z", "M0 46C20 34 40 36 56 46S84 50 96 42V64H0z"],
  // Window
  ["M0 0H96V64H0z", "M30 8H46V28H30zM50 8H66V28H50zM30 32H46V54H30zM50 32H66V54H50z"],
  // Bridge
  ["M0 50H96V64H0z", "M0 40H96V44H0zM24 12H28V52H24zM68 12H72V52H68zM26 12C38 38 58 38 70 12V16C58 42 38 42 26 16z"],
];
const PICKS = [1, 7];

/** Two strips of film. `blank` leaves the frames empty: a scan that found nothing. */
export default function ContactSheet({ blank }: { blank: boolean }) {
  return (
    <svg className="sheet" viewBox={`-8 -8 ${PITCH * PER_STRIP + 24} ${STRIP_H * 2 + 28}`} aria-hidden="true">
      <defs>
        <pattern id="holes" width={(PITCH * PER_STRIP + 8) / 40} height={STRIP_H - 13} patternUnits="userSpaceOnUse">
          <rect className="hole" x="4" y="4" width="6" height="5" rx="1" />
        </pattern>
      </defs>
      {[0, 1].map((strip) => (
        <g key={strip} transform={`translate(0 ${strip * (STRIP_H + 12)})`}>
          <rect className="film" width={PITCH * PER_STRIP + 8} height={STRIP_H} />
          <rect fill="url(#holes)" width={PITCH * PER_STRIP + 8} height={STRIP_H} />
          {SCENES.slice(strip * PER_STRIP, (strip + 1) * PER_STRIP).map((scene, i) => (
            <g key={i} transform={`translate(${8 + i * PITCH} 16)`}>
              <rect className="shot" width={FRAME_W} height={FRAME_H} />
              {!blank && scene.map((path) => <path key={path} className="scene" d={path} />)}
            </g>
          ))}
        </g>
      ))}
      {!blank &&
        PICKS.map((pick) => (
          <PencilMark
            key={pick}
            x={8 + (pick % PER_STRIP) * PITCH}
            y={16 + Math.floor(pick / PER_STRIP) * (STRIP_H + 12)}
            width={FRAME_W}
            height={FRAME_H}
          />
        ))}
    </svg>
  );
}
