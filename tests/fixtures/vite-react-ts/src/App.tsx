import { useMemo, useState } from "react";
import { TaskCard } from "./components/TaskCard";
import "./App.css";

interface Task {
  id: number;
  title: string;
  done: boolean;
}

const seed: Task[] = [
  { id: 1, title: "Write the release notes", done: true },
  { id: 2, title: "Review the converter output", done: false },
  { id: 3, title: "Ship the alpha", done: false },
];

export default function App() {
  const [tasks, setTasks] = useState<Task[]>(seed);
  const [filter, setFilter] = useState<"all" | "open">("all");
  const visible = useMemo(
    () => tasks.filter((t) => filter === "all" || !t.done),
    [tasks, filter],
  );
  const openCount = tasks.filter((t) => !t.done).length;

  return (
    <main className="board">
      <header className="board-header">
        <h1>Task Board</h1>
        <p>{openCount} open tasks</p>
        <button onClick={() => setFilter(filter === "all" ? "open" : "all")}>
          {filter === "all" ? "Show open only" : "Show everything"}
        </button>
      </header>
      {visible.length === 0 ? (
        <p className="empty">Nothing here. Enjoy the quiet.</p>
      ) : (
        <ul className="task-list">
          {visible.map((task) => (
            <TaskCard
              key={task.id}
              title={task.title}
              done={task.done}
              onToggle={() =>
                setTasks((prev) =>
                  prev.map((t) =>
                    t.id === task.id ? { ...t, done: !t.done } : t,
                  ),
                )
              }
            />
          ))}
        </ul>
      )}
      <footer>
        <small>Built with Vite and React</small>
      </footer>
    </main>
  );
}
