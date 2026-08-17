import { Handle, Position } from "@xyflow/react";

const sides = [
  { id: "top", position: Position.Top },
  { id: "right", position: Position.Right },
  { id: "bottom", position: Position.Bottom },
  { id: "left", position: Position.Left },
] as const;

export function NodeHandles() {
  return <>{sides.map(({ id, position }) => <Handle key={id} id={id} type="source" position={position} />)}</>;
}
