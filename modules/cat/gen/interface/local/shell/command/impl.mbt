// Hand-written implementation of the generated `command` interface.

fn empty_bytes() -> FixedArray[Byte] {
  @utf8.encode("").to_fixedarray()
}

///|
pub fn exec(args : Array[String], stdin : FixedArray[Byte]) -> Result[CommandOutput, String] {
  // Real `cat` copies stdin/file bytes. File reading needs WASI fs (next step),
  // so with no pipe we keep a visible placeholder instead of failing.
  if stdin.length() > 0 {
    return Ok({ stdout: stdin, stderr: empty_bytes(), exit_code: 0 })
  }
  let message = "cat (wasm) received " + args.length().to_string() + " args\n"
  Ok({
    stdout: @utf8.encode(message).to_fixedarray(),
    stderr: empty_bytes(),
    exit_code: 0,
  })
}
