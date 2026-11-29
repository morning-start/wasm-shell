Host-facing world: only the export matters. WASI imports are supplied to
the linker by wasmtime-wasi, so the host world stays small.