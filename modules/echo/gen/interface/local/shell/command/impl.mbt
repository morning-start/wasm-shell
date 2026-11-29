// Hand-written implementation of the generated `command` interface.

fn empty_bytes() -> FixedArray[Byte] {
  @utf8.encode("").to_fixedarray()
}

///|
pub fn exec(args : Array[String], _stdin : FixedArray[Byte]) -> Result[CommandOutput, String] {
  let mut out = ""
  for i = 1; i < args.length(); i = i + 1 {
    if i > 1 {
      out = out + " "
    }
    out = out + args[i]
  }
  Ok({
    stdout: @utf8.encode(out + "\n").to_fixedarray(),
    stderr: empty_bytes(),
    exit_code: 0,
  })
}
