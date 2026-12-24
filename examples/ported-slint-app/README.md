# Ported Slint App Example

![Before and After Preview](preview.png)

A minimal Electron HTML desktop source ported to a **Slint 1.9** native scaffold via `rustport`:

```bash
rustport port --source examples/ported-slint-app/source \
  --output examples/ported-slint-app/ported \
  --framework slint --copy-assets --no-config --json
```
