The single unit of execution the host dispatches to.

Every capability module (cat, echo, grep, ...) implements this interface
and is compiled to a WebAssembly component exporting the `command` world.