const notes = [
  { slug: "first-pour", title: "First pour of the season", minutes: 4 },
  { slug: "tool-care", title: "Keeping edges honest", minutes: 6 },
  { slug: "winter-store", title: "Storing stock for winter", minutes: 3 },
];

export default function Home() {
  return (
    <main className="notes">
      <h1>Latest notes</h1>
      <ul>
        {notes.map((note) => (
          <li key={note.slug}>
            <a href={`/notes/${note.slug}`}>{note.title}</a>
            <span> {note.minutes} min read</span>
          </li>
        ))}
      </ul>
    </main>
  );
}
