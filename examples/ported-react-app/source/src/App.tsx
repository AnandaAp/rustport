import { useState } from "react";

export default function App() {
  const [done, setDone] = useState(false);
  return (
    <main className="board">
      <img src="/logo.svg" alt="logo" />
      <h1>Task Board</h1>
      <label>
        <input type="checkbox" checked={done} onChange={() => setDone(!done)} />
        Ship the port
      </label>
    </main>
  );
}
