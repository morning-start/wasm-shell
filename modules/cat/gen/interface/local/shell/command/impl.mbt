// Hand-written implementation of the generated `command` interface.

///|
pub fn exec(args : Array[String]) -> Result[CommandOutput, String] {
  Ok({
    stdout: "cat (wasm) received " + args.length().to_string() + " args\n",
    stderr: "",
    exit_code: 0,
  })
}
