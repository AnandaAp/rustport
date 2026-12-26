import { Router } from "express";

const router = Router();

router.get("/api/channels", (_req, res) => {
  res.json({ channels: ["stable", "beta", "canary"] });
});

router.put("/api/channels/:name/freeze", (req, res) => {
  res.json({ channel: req.params.name, frozen: true });
});

export default router;
