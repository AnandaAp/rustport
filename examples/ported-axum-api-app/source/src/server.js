import express from "express";

const app = express();

app.get("/health", (_req, res) => res.json({ ok: true }));
app.get("/api/orders/:id", (req, res) => res.json({ id: req.params.id }));
app.post("/api/orders", (_req, res) => res.status(201).json({ created: true }));
app.all("/api/legacy/*", (_req, res) => res.status(410).end());
