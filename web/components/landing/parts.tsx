export type AgentId = "claude-code" | "codex" | "antigravity";

export const Mark = ({ id, size = 20 }: { id: AgentId; size?: number }) => <img src={`/agents/marks/${id}.svg`} alt="" width={size} height={size} />;

export const SceneButton = ({ control }: { control: { label: string; hidden: boolean; press: () => void } }) =>
  control.hidden ? null : <button type="button" className="nl-control" onClick={control.press}>{control.label}</button>;
