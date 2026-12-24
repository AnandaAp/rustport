const express = require('express');
const app = express();

// Multi-line template literal with fake route & block comment marker must be ignored
const banner = `app.get('/fake-open', noop)
/* unclosed comment marker
app.post('/fake-inside-template', noop)
`;

app.get('/health', (_req, res) => res.json({ ok: true }));
app.post('/users', (req, res) => res.status(201).json({ id: 1 }));
// Non-router client call must be ignored
axios.get('/external/ignore');
