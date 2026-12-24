export interface PositionedNode {
  id: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface GraphBounds {
  minX: number;
  minY: number;
  width: number;
  height: number;
  viewBox: string;
}

function rectsOverlap(a: PositionedNode, b: PositionedNode, gap = 14): boolean {
  return (
    a.x < b.x + b.width + gap &&
    a.x + a.width + gap > b.x &&
    a.y < b.y + b.height + gap &&
    a.y + a.height + gap > b.y
  );
}

/**
 * Deterministic collision-free multi-ring radial layout for Knowledge Graph pill nodes.
 * First node (highest score) sits at the focal center; remaining nodes fill concentric
 * elliptical rings sized to guarantee zero bounding-box overlap at any node count.
 */
export function layoutGraphNodes(ids: string[]): Record<string, PositionedNode> {
  const result: Record<string, PositionedNode> = {};
  const width = 168;
  const height = 46;
  const cx = 380;
  const cy = 220;

  if (ids.length === 0) return result;

  const placed: PositionedNode[] = [];
  const center: PositionedNode = { id: ids[0], x: cx - width / 2, y: cy - height / 2, width, height };
  result[ids[0]] = center;
  placed.push(center);

  const rest = ids.slice(1);
  let cursor = 0;
  let ring = 1;

  while (cursor < rest.length) {
    const rx = ring * 235;
    const ry = ring * 138;
    const remaining = rest.length - cursor;
    const maxTry = Math.min(remaining, ring * 7 + 2);

    let chosen: PositionedNode[] = [];
    for (let count = maxTry; count >= 1; count -= 1) {
      const phase = ring % 2 === 0 ? Math.PI / count : 0;
      const candidate: PositionedNode[] = [];
      for (let i = 0; i < count; i += 1) {
        const angle = (2 * Math.PI * i) / count - Math.PI / 2 + phase;
        candidate.push({
          id: rest[cursor + i],
          x: Math.round(cx + rx * Math.cos(angle) - width / 2),
          y: Math.round(cy + ry * Math.sin(angle) - height / 2),
          width,
          height,
        });
      }

      let hasCollision = false;
      for (let i = 0; i < candidate.length && !hasCollision; i += 1) {
        for (let j = i + 1; j < candidate.length; j += 1) {
          if (rectsOverlap(candidate[i], candidate[j])) {
            hasCollision = true;
            break;
          }
        }
        for (let p = 0; p < placed.length && !hasCollision; p += 1) {
          if (rectsOverlap(candidate[i], placed[p])) {
            hasCollision = true;
            break;
          }
        }
      }

      if (!hasCollision) {
        chosen = candidate;
        break;
      }
    }

    if (chosen.length === 0) {
      ring += 1;
      continue;
    }

    for (const node of chosen) {
      result[node.id] = node;
      placed.push(node);
    }
    cursor += chosen.length;
    ring += 1;
  }

  return result;
}

/**
 * Computes an SVG viewBox that fits all positioned nodes cleanly with padding.
 */
export function computeGraphBounds(
  positions: Record<string, PositionedNode>,
  padding = 44,
): GraphBounds {
  const nodes = Object.values(positions);
  if (nodes.length === 0) {
    return { minX: 0, minY: 0, width: 760, height: 440, viewBox: "0 0 760 440" };
  }

  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;

  for (const n of nodes) {
    if (n.x < minX) minX = n.x;
    if (n.y < minY) minY = n.y;
    if (n.x + n.width > maxX) maxX = n.x + n.width;
    if (n.y + n.height > maxY) maxY = n.y + n.height;
  }

  const rawW = maxX - minX + padding * 2;
  const rawH = maxY - minY + padding * 2;
  const width = Math.max(760, Math.ceil(rawW));
  const height = Math.max(440, Math.ceil(rawH));
  const cx = (minX + maxX) / 2;
  const cy = (minY + maxY) / 2;
  const bx = Math.round(cx - width / 2);
  const by = Math.round(cy - height / 2);

  return {
    minX: bx,
    minY: by,
    width,
    height,
    viewBox: `${bx} ${by} ${width} ${height}`,
  };
}
