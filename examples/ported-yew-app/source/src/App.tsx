import { useState } from "react";

export default function App() {
  const [saved, setSaved] = useState(false);
  return (
    <section className="notes">
      <h1>Quick Notes</h1>
      <p>Keep drafts synced in pure Rust WASM.</p>
      <button onClick={() => setSaved(true)}>
        {saved ? "Saved" : "Save Note"}
      </button>
    </section>
  );
}
