export interface PositionedNode {
  id: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * Deterministic radial layout for Knowledge Graph pill nodes inside a 760x440 canvas.
 * First node (highest score) sits at the focal center; remaining nodes distribute evenly around it.
 */
export function layoutGraphNodes(ids: string[]): Record<string, PositionedNode> {
  const result: Record<string, PositionedNode> = {};
  const width = 168;
  const height = 46;
  const cx = 380;
  const cy = 220;

  if (ids.length === 0) return result;

  result[ids[0]] = { id: ids[0], x: cx - width / 2, y: cy - height / 2, width, height };

  const rest = ids.slice(1);
  const rx = 250;
  const ry = 150;
  rest.forEach((id, idx) => {
    const angle = (2 * Math.PI * idx) / Math.max(rest.length, 1) - Math.PI / 2;
    const x = Math.round(cx + rx * Math.cos(angle) - width / 2);
    const y = Math.round(cy + ry * Math.sin(angle) - height / 2);
    result[id] = { id, x, y, width, height };
  });

  return result;
}
