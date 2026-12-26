import express from "express";

const app = express();

app.post("/api/auth/login", (_req, res) => {
  res.json({ token: "jwt-placeholder", mfaRequired: true });
});

app.post("/api/auth/refresh", (_req, res) => {
  res.json({ token: "refreshed-jwt" });
});

app.post("/api/auth/logout", (_req, res) => {
  res.status(204).end();
});

app.get("/api/auth/me", (_req, res) => {
  res.json({ user: "alex@acme.dev", role: "admin" });
});

app.get("/api/auth/sessions/:sessionId", (req, res) => {
  res.json({ id: req.params.sessionId, active: true });
});

app.delete("/api/auth/sessions/:sessionId", (_req, res) => {
  res.status(204).end();
});

export default app;
