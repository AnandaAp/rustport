import express from "express";

const app = express();
app.use(express.json());

app.get("/api/health", (_req, res) => {
  res.json({ status: "ok", service: "release-studio" });
});

app.get("/api/version", (_req, res) => {
  res.json({ version: "2.1.0" });
});

export default app;
