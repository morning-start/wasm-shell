// Hand-written implementation of the generated `command` interface.

///|
pub fn exec(args : Array[String]) -> Result[CommandOutput, String] {
  let mut out = ""
  for i = 1; i < args.length(); i = i + 1 {
    if i > 1 {
      out = out + " "
    }
    out = out + args[i]
  }
  Ok({ stdout: out + "\n", stderr: "", exit_code: 0 })
}
