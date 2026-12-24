# Ported Yew App Example

![Before and After Preview](preview.png)

A small React TSX source ported to a **Yew 0.21** CSR scaffold via `rustport`:

```bash
rustport port --source examples/ported-yew-app/source \
  --output examples/ported-yew-app/ported \
  --framework yew --copy-assets --no-config --json
```

Includes `ported/index.html` with `assets/src/style.css` wired via Trunk and `ported/src/converted/app.rs` (`html!` macro + `use_state`).
