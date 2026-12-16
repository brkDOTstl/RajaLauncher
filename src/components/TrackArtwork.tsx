import { memo } from "react";

// Static, local vector art. The platter and staff never run an animation loop.
const ticks = (count: number, r: number, length: number) => {
  let path = "";
  for (let i = 0; i < count; i++) {
    const a = (2 * Math.PI * i) / count;
    const x = Math.cos(a), y = Math.sin(a);
    path += "M" + (r*x).toFixed(2) + " " + (r*y).toFixed(2) + "l" +
      (x*length).toFixed(2) + " " + (y*length).toFixed(2);
  }
  return path;
};
const shortTicks = ticks(144, 159, 4);
const longTicks = ticks(36, 159, 9);
const bars = [17, 32, 47, 27, 41, 23, 12];
const lines = Array.from({ length: 22 }, (_, i) => i);
const rings = Array.from({ length: 18 }, (_, i) => 64 + 4 * i);

export const TrackArtwork = memo(function TrackArtwork() {
  return (
    <svg className="track-art" viewBox="0 0 540 250" fill="none" aria-hidden="true"
      preserveAspectRatio="xMaxYMid slice" focusable="false">
      <defs>
        <linearGradient id="plate" x1="-170" y1="-140" x2="150" y2="130" gradientUnits="userSpaceOnUse">
          <stop stopColor="#a3efff"/><stop offset=".16" stopColor="#407e9d"/>
          <stop offset=".34" stopColor="#172f51"/><stop offset=".54" stopColor="#7ee7fa"/>
          <stop offset=".68" stopColor="#305284"/><stop offset=".94" stopColor="#7284d8"/>
          <stop offset="1" stopColor="#b8dbff"/>
        </linearGradient>
        <linearGradient id="disc-edge" x1="-165" x2="165" gradientUnits="userSpaceOnUse">
          <stop stopColor="#466789"/><stop offset=".15" stopColor="#0e223a"/>
          <stop offset=".34" stopColor="#426485"/><stop offset=".51" stopColor="#092b48"/>
          <stop offset=".79" stopColor="#11223c"/><stop offset="1" stopColor="#6168a5"/>
        </linearGradient>
        <linearGradient id="vinyl" x1="63" y1="-152" x2="-60" y2="152" gradientUnits="userSpaceOnUse">
          <stop stopColor="#09132a"/><stop offset=".28" stopColor="#0d223e"/>
          <stop offset=".48" stopColor="#1d4160"/><stop offset=".66" stopColor="#071425"/>
          <stop offset=".89" stopColor="#0c1731"/><stop offset="1" stopColor="#324873"/>
        </linearGradient>
        <linearGradient id="staff"><stop stopColor="#49b8e0" stopOpacity="0"/><stop offset=".4" stopColor="#55edff"/>
          <stop offset="1" stopColor="#878fff"/></linearGradient>
        <linearGradient id="flare" x1="0" x2=".95" y1="1" y2=".1">
          <stop stopColor="#00ccff" stopOpacity=".06"/><stop offset=".52" stopColor="#60eaff" stopOpacity=".65"/>
          <stop offset="1" stopColor="#676aff" stopOpacity=".18"/>
        </linearGradient>
        <radialGradient id="label"><stop stopColor="#18334b"/><stop offset="1" stopColor="#09182c"/></radialGradient>
        <radialGradient id="beam"><stop stopColor="#39ddff" stopOpacity=".52"/><stop offset="1" stopColor="#39ceff" stopOpacity="0"/></radialGradient>
        <pattern id="dots" width="13" height="13" patternUnits="userSpaceOnUse">
          <circle cx="1" cy="1" r=".7" fill="#93dfff" opacity=".34"/>
        </pattern>
      </defs>
      <path fill="url(#dots)" d="M89 0H540V250H89Z" opacity=".8"/>
      {lines.map(i => (
        <path key={i} stroke="url(#staff)" opacity={i % 7 === 0 ? ".7" : ".22"}
          strokeWidth={i % 7 === 0 ? "1.2" : ".62"}
          d={"M-35 "+(178+i*3)+"C91 "+(259-i*5)+" 116 "+(41+i*7)+" 220 "+(123+i*3)+"S420 "+(226-i*7)+" 590 "+(16+i*4)}/>
      ))}
      <g stroke="#80f1ff" strokeWidth="1.2" opacity=".68">
        <path d="M116 62h9m-4.5-4.5v9M496 203h10m-5-5v10M190 218h8m-4-4v8"/>
      </g>
      <g transform="translate(338 123) rotate(-20) scale(1 .646)">
        <circle r="242" stroke="#9ba9ff" opacity=".26" strokeDasharray="1 5"/>
        <circle r="223" stroke="url(#staff)" opacity=".3"/>
        <circle r="207" stroke="#69dbff" strokeDasharray="59 44 2 11 3 140" opacity=".8"/>
        <circle r="190" stroke="#7edfff" opacity=".25"/>
        <circle r="184" stroke="#7edfff" opacity=".72" strokeDasharray="1 8"/>
        <ellipse cy="33" rx="189" ry="182" fill="#09142a" opacity=".78"/>
        <ellipse cy="51" rx="214" ry="170" fill="url(#beam)"/>
        <g transform="translate(-7 23)">
          <circle r="171" fill="#0b1123" stroke="#334978" strokeWidth="2"/>
          <circle r="168" stroke="url(#staff)" strokeWidth="2"/>
        </g>
        <path d="M-171 0H171L166 13A171 171 0 0 1-176 13Z" fill="url(#disc-edge)"/>
        <circle cx="-4" cy="12" r="170" fill="url(#disc-edge)" stroke="url(#plate)" strokeWidth="1.5"/>
        <circle cx="-2" cy="6" r="170" stroke="#4eeeff" strokeWidth="2" opacity=".78"/>
        <circle r="171" fill="#101d35" stroke="url(#plate)" strokeWidth="2.5"/>
        <path d={shortTicks} stroke="#a5d7ff" opacity=".7" strokeWidth="1.5"/>
        <path d={longTicks} stroke="#bbebff" strokeWidth="2"/>
        <circle r="153" stroke="#000c1c" strokeWidth="8"/>
        <circle r="151" stroke="url(#staff)" strokeWidth="3"/>
        <circle r="146" fill="url(#vinyl)" stroke="url(#plate)"/>
        <path d="M0 0L-137-48A145 145 0 0 1-38-140Z" fill="url(#flare)" opacity=".48"/>
        <path d="M0 0L137 48A145 145 0 0 1 38 140Z" fill="url(#flare)" opacity=".36"/>
        {rings.map((r, i) => <circle key={r} r={r} stroke="#93d7ff" strokeWidth={i%4===0?1.2:.6} opacity={i%4===0?.27:.17}/>)}
        <circle r="139" stroke="url(#staff)" strokeWidth="2" strokeDasharray="235 86 70 47 5 430"/>
        <circle r="117" stroke="#6ecfff" strokeDasharray="1 6" opacity=".6"/>
        <circle r="80" stroke="#4ceafe" strokeWidth="2" strokeDasharray="110 120 31 22 5 214"/>
        <circle r="61" fill="url(#label)" stroke="url(#plate)" strokeWidth="2"/>
        <circle r="54" stroke="#72dfff" strokeDasharray="44 18 12 11" opacity=".65"/>
        <g transform="rotate(2) skewX(-12)">
          {bars.map((h,i)=><rect key={i} x={i*9-30} y={-h/2} width="5" height={h} rx="2.5"
            fill={i===3?"#ffffff":"#72f4ff"}/>)}
        </g>
      </g>
      <path d="M110 175l58-20m291-48L540 78M103 184l23-8m361-69 84-30" stroke="url(#staff)" strokeWidth="2"/>
    </svg>
  );
});
