// Hand-written implementation of the generated `command` interface.
//
// `cat` reads files through WASI filesystem, relative to the host-provided
// preopen (guest path "."). Anything outside that preopen is rejected by the
// WASI implementation before it reaches us.

fn empty_bytes() -> FixedArray[Byte] {
  @utf8.encode("").to_fixedarray()
}

fn mount_matches(mount : String, path : String) -> Bool {
  mount == "/" ||
  path == mount ||
  (path.has_prefix(mount) && path.get_char(mount.length()) == Some('/'))
}

fn resolve(path : String) -> Result[(@types.Descriptor, String), @types.ErrorCode] {
  let dirs = @preopens.get_directories()
  if dirs.length() == 0 {
    return Err(@types.ErrorCode::NOT_PERMITTED)
  }
  let absolute = match path.get_char(0) {
    Some('/') => true
    _ => false
  }
  if absolute {
    let mut best = -1
    let mut best_len = -1
    for i = 0; i < dirs.length(); i = i + 1 {
      let name = dirs[i].1
      if mount_matches(name, path) && name.length() > best_len {
        best = i
        best_len = name.length()
      }
    }
    if best < 0 {
      return Err(@types.ErrorCode::NOT_PERMITTED)
    }
    let name = dirs[best].1
    let mut rel = if name == "/" {
      path.substring(start=1)
    } else if path == name {
      ""
    } else {
      path.substring(start=name.length() + 1)
    }
    if rel == "" {
      rel = "."
    }
    Ok((dirs[best].0, rel))
  } else {
    for i = 0; i < dirs.length(); i = i + 1 {
      if dirs[i].1 == "." {
        return Ok((dirs[i].0, path))
      }
    }
    Ok((dirs[0].0, path))
  }
}

fn error_text(code : @types.ErrorCode) -> String {
  match code {
    @types.ErrorCode::NO_ENTRY => "no such file or directory"
    @types.ErrorCode::ACCESS => "permission denied"
    @types.ErrorCode::NOT_PERMITTED => "permission denied"
    @types.ErrorCode::IS_DIRECTORY => "is a directory"
    @types.ErrorCode::NOT_DIRECTORY => "not a directory"
    @types.ErrorCode::READ_ONLY => "read-only file system"
    _ => "i/o error"
  }
}

fn read_file(dir : @types.Descriptor, path : String) -> Result[FixedArray[Byte], @types.ErrorCode] {
  let file = match dir.open_at(
    @types.PathFlags::default(),
    path,
    @types.OpenFlags::default(),
    @types.DescriptorFlags::default().set(@types.DescriptorFlagsFlag::READ),
  ) {
    Ok(file) => file
    Err(code) => return Err(code)
  }

  let mut chunks : Bytes = @utf8.encode("")
  let mut offset : UInt64 = 0
  let chunk_size : UInt64 = 65536
  while true {
    let (data, eof) = match file.read(chunk_size, offset) {
      Ok(pair) => pair
      Err(code) => return Err(code)
    }
    if data.length() > 0 {
      chunks = chunks.add(Bytes::from_fixedarray(data))
      offset = offset + data.length().to_uint64()
    }
    if eof || data.length() == 0 {
      break
    }
  }
  Ok(chunks.to_fixedarray())
}

///|
pub fn exec(args : Array[String], stdin : FixedArray[Byte]) -> Result[CommandOutput, String] {
  if args.length() <= 1 {
    // No file operands: behave like a filter and copy stdin.
    return Ok({ stdout: stdin, stderr: empty_bytes(), exit_code: 0 })
  }

  let dirs = @preopens.get_directories()
  if dirs.length() == 0 {
    return Ok({
      stdout: empty_bytes(),
      stderr: @utf8.encode("cat: no preopened directory\n").to_fixedarray(),
      exit_code: 1,
    })
  }

  let mut out : Bytes = @utf8.encode("")
  let mut err : Bytes = @utf8.encode("")
  let mut exit_code : UInt = 0

  for i = 1; i < args.length(); i = i + 1 {
    match resolve(args[i]) {
      Ok(target) => {
        match read_file(target.0, target.1) {
          Ok(data) => out = out.add(Bytes::from_fixedarray(data))
          Err(code) => {
            err = err.add(@utf8.encode("cat: " + args[i] + ": " + error_text(code) + "\n"))
            exit_code = 1
          }
        }
      }
      Err(code) => {
        err = err.add(@utf8.encode("cat: " + args[i] + ": " + error_text(code) + "\n"))
        exit_code = 1
      }
    }
  }

  Ok({
    stdout: out.to_fixedarray(),
    stderr: err.to_fixedarray(),
    exit_code,
  })
}