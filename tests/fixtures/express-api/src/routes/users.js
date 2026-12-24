const express = require('express');
const router = express.Router();

router.get('/users/:id', (req, res) => res.json({ id: req.params.id }));
router.delete('/users/:id', (req, res) => res.status(204).end());

module.exports = router;
