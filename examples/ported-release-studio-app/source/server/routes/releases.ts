import { Router } from "express";

const router = Router();

router.get("/api/releases", (_req, res) => {
  res.json({ items: [] });
});

router.post("/api/releases", (_req, res) => {
  res.status(201).json({ created: true });
});

router.get("/api/releases/:id", (req, res) => {
  res.json({ id: req.params.id });
});

router.post("/api/releases/:id/promote", (req, res) => {
  res.json({ id: req.params.id, promoted: true });
});

router.delete("/api/releases/:id", (req, res) => {
  res.json({ id: req.params.id, deleted: true });
});

router.get("/api/releases/:id/artifacts/*filePath", (req, res) => {
  res.json({ id: req.params.id, path: req.params.filePath });
});

export default router;
