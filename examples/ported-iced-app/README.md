# Ported iced App Example

![Before and After Preview](preview.png)

A minimal Electron HTML desktop source ported to an **iced 0.13** native scaffold via `rustport`:

```bash
rustport port --source examples/ported-iced-app/source \
  --output examples/ported-iced-app/ported \
  --framework iced --copy-assets --no-config --json
```
