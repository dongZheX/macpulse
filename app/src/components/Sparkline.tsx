import React from "react";

interface SparklineProps {
  data: number[];
  max?: number;
  color: string;
  height?: number;
  id: string;
}

export const Sparkline: React.FC<SparklineProps> = ({
  data,
  max = 100,
  color,
  height = 52,
  id,
}) => {
  const width = 240;
  const safeData = data.length >= 2 ? data : [0, ...(data.length ? data : [0])];
  const peak = Math.max(max, ...safeData, 1);
  const stepX = width / (safeData.length - 1);

  const coords = safeData.map((val, i) => {
    const x = i * stepX;
    const ratio = Math.min(1, Math.max(0, val / peak));
    const y = height - 4 - ratio * (height - 10);
    return { x, y };
  });

  const linePath = coords
    .map((p, idx) => `${idx === 0 ? "M" : "L"} ${p.x.toFixed(1)} ${p.y.toFixed(1)}`)
    .join(" ");

  const areaPath = `${linePath} L ${width} ${height} L 0 ${height} Z`;
  const last = coords[coords.length - 1];

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="w-full overflow-visible"
      style={{ height }}
      preserveAspectRatio="none"
    >
      <defs>
        <linearGradient id={`grad-${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.34" />
          <stop offset="100%" stopColor={color} stopOpacity="0.0" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill={`url(#grad-${id})`} />
      <path
        d={linePath}
        fill="none"
        stroke={color}
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        vectorEffect="non-scaling-stroke"
      />
      <circle cx={last.x} cy={last.y} r="3" fill={color} />
    </svg>
  );
};
