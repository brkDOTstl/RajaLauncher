import { memo } from "react";

/** Flat, cropped lanes echo the slant of the launcher mark. Purely decorative. */
export const TrackArtwork = memo(function TrackArtwork() {
  return (
    <svg className="track-art" viewBox="0 0 540 250" preserveAspectRatio="xMaxYMid slice"
      aria-hidden="true" focusable="false" fill="none">
      <defs>
        <pattern id="lane-dots" width="12" height="12" patternUnits="userSpaceOnUse">
          <circle cx="1" cy="1" r=".85" fill="#78add6" opacity=".42"/>
        </pattern>
        <pattern id="lane-hatch" width="6" height="6" patternUnits="userSpaceOnUse">
          <path d="M1 0V6" stroke="#89cbfa" strokeOpacity=".44"/>
        </pattern>
      </defs>
      <path d="M52 43h176v61H52Zm290 138h190v61H342Z" fill="url(#lane-dots)"/>
      <g transform="translate(334 125) skewX(-32)">
        <path fill="#183755" d="M-156 30h38v130h-38zM-42-162h34V-58h-34zM110-154h68V-50h-68z"/>
        <path stroke="#2e5377" d="M-180 10v160M-99-180V77M-62-52V170M35-170V24M92-42v208M204-180v220"/>
        <path fill="url(#lane-hatch)" d="M-125-118h16v103h-16zM46 52h28v112H46zM159-18h18v56h-18z"/>
        <path fill="#255581" d="M-87 4h16v59h-16zM-51 86h26v74h-26zM45-168h28v71H45zM188 58h11v88h-11z"/>
        <path fill="#3974d6" d="M-50-30h26V70h-26zM86-155h10v57H86zM105 13h29v90h-29z"/>
        <path fill="#4ecbe9" d="M-13-81h34V41h-34zM47-52h24V8H47z"/>
        <path fill="#89ecf6" d="M-13 51h34v17h-34zM-85-45h12v23h-12z"/>
        <path fill="#8294ef" d="M104-77h30v74h-30zM-151-36h6v33h-6z"/>
        <path stroke="#70b6e7" strokeWidth="1.5" d="M-136 56v38M-105 83v32M-13 84h34v63M49-66v-14h21v14M155 66v41"/>
        <path fill="#6492b8" d="M-226 56h35v3h-35zM-226 63h16v3h-16zM139-88h30v3h-30z"/>
      </g>
    </svg>
  );
});
