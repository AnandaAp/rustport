# Ported egui App Example

![Before and After Preview](preview.png)

A minimal Electron HTML desktop source ported to an **egui / eframe 0.31** native scaffold via `rustport`:

```bash
rustport port --source examples/ported-egui-app/source \
  --output examples/ported-egui-app/ported \
  --framework egui --copy-assets --no-config --json
```
