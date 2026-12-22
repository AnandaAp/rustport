interface Props {
  title: string;
  done: boolean;
  onToggle: () => void;
}

export function TaskCard({ title, done, onToggle }: Props) {
  return (
    <li className={done ? "task done" : "task"}>
      <label>
        <input type="checkbox" checked={done} onChange={onToggle} />
        <span>{title}</span>
      </label>
      {done && <span className="badge">done</span>}
    </li>
  );
}
