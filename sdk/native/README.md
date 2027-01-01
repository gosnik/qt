# Native provider ABI v1

`qt_native_provider_v1.json` is the reviewed source of truth for the stable
v1 ABI. It generates both public declarations:

- `qt_native_provider.h` for C/C++ providers;
- `crates/qt-extensions/src/workbench/native_abi.rs` for the Rust host.

Regenerate after an approved contract edit:

```sh
python3 sdk/native/generate_abi.py
```

Use `python3 sdk/native/generate_abi.py --check` in CI or before committing to
reject drift. `sdk/check-providers.sh` runs that check before its independent
C layout and fault probes. Those probes intentionally do not consume the Rust
declarations, so generation does not replace ABI conformance testing.

## v1 compatibility

The v1 names, status values, field order, C calling convention and
`workspace_provider_get_api` symbol are frozen. Additions require a new ABI
version or a tail-compatible versioned table; do not reorder or reinterpret a
v1 field. Providers must reject an unsupported requested ABI and must not
write beyond the host-supplied table size.

Byte spans and host callbacks are borrowed only while `create` or `invoke` is
executing. A successful invocation writes exactly one bounded UTF-8 JSON reply.
The provider owns its instance until `destroy`; the host keeps a trusted native
library loaded through process exit.
