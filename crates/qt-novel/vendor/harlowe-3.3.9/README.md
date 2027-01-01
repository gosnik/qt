# Harlowe 3.3.9 runtime

Leon Arnott's Harlowe 3.3.9, distributed by [Twine 2.12.1](https://github.com/klembot/twinejs/releases/tag/2.12.1). The stock format descriptor identifies the license as [Zlib](https://opensource.org/license/zlib). The unmodified HTML template includes its original dependency notices. The editor setup function is excluded.

The source file in the verified web distribution is `web/story-formats/harlowe-3.3.9/format.js`, SHA-256 `803a0d9d4fb8c3c1c99eaf16f37db6feaad72e36fc7e5f6c5a168465419895f3`. Decode only its JSON string field, without executing JavaScript.

```python
import json, pathlib
raw = pathlib.Path("format.js").read_text(encoding="utf-8")
source, _ = json.JSONDecoder().raw_decode(raw.split('"source":', 1)[1])
pathlib.Path("source.html").write_bytes(source.encode("utf-8"))
```

Template SHA-256 is `6c1d225bd64d6da6f279aeb29dfc1a8bfd5590f780fec9ec9f7b7825e09c319c`.
