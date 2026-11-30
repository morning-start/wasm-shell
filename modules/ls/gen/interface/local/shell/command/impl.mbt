// Hand-written implementation of the generated `command` interface.
//
// `ls` lists a WASI preopen directory. Paths are relative to the host-granted
// root; absolute paths and `..` escapes are rejected by the WASI layer.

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

fn cwd_dir() -> Result[@types.Descriptor, @types.ErrorCode] {
  let dirs = @preopens.get_directories()
  for i = 0; i < dirs.length(); i = i + 1 {
    if dirs[i].1 == "." {
      return Ok(dirs[i].0)
    }
  }
  if dirs.length() > 0 {
    Ok(dirs[0].0)
  } else {
    Err(@types.ErrorCode::NOT_PERMITTED)
  }
}

fn error_text(code : @types.ErrorCode) -> String {
  match code {
    @types.ErrorCode::NO_ENTRY => "no such file or directory"
    @types.ErrorCode::ACCESS => "permission denied"
    @types.ErrorCode::NOT_PERMITTED => "permission denied"
    @types.ErrorCode::IS_DIRECTORY => "is a directory"
    @types.ErrorCode::NOT_DIRECTORY => "not a directory"
    _ => "i/o error"
  }
}

fn is_hidden(name : String) -> Bool {
  match name.get_char(0) {
    Some('.') => true
    _ => false
  }
}

fn starts_with_dash(text : String) -> Bool {
  match text.get_char(0) {
    Some('-') => true
    _ => false
  }
}

fn read_names(dir : @types.Descriptor) -> Result[Array[String], @types.ErrorCode] {
  let stream = match dir.read_directory() {
    Ok(stream) => stream
    Err(code) => return Err(code)
  }
  let names : Array[String] = []
  while true {
    match stream.read_directory_entry() {
      Ok(Some(entry)) => {
        let name = entry.name
        if name != "." && name != ".." {
          names.push(name)
        }
      }
      Ok(None) => break
      Err(code) => return Err(code)
    }
  }
  Ok(names)
}

fn compare_names(a : String, b : String) -> Int32 {
  let la = a.length()
  let lb = b.length()
  let n = if la < lb { la } else { lb }
  let mut i = 0
  while i < n {
    let ca = a.at(i)
    let cb = b.at(i)
    if ca < cb {
      return -1
    }
    if ca > cb {
      return 1
    }
    i = i + 1
  }
  if la < lb {
    -1
  } else if la > lb {
    1
  } else {
    0
  }
}

fn append_names(
  out : String,
  names : Array[String],
  show_all : Bool,
  almost_all : Bool,
) -> String {
  let visible : Array[String] = []
  for name in names {
    if show_all || almost_all || not(is_hidden(name)) {
      visible.push(name)
    }
  }
  if show_all {
    visible.push(".")
    visible.push("..")
  }
  visible.sort_by(compare_names)
  let mut result = out
  for name in visible {
    result = result + name + "\n"
  }
  result
}

///|
pub fn exec(args : Array[String], _stdin : FixedArray[Byte]) -> Result[CommandOutput, String] {
  let mut show_all = false
  let mut almost_all = false
  let operands : Array[String] = []
  let mut options_done = false
  let mut i = 1
  while i < args.length() {
    let arg = args[i]
    if not(options_done) && arg == "--" {
      options_done = true
    } else if not(options_done) && arg.length() > 1 && starts_with_dash(arg) {
      let mut j = 1
      while j < arg.length() {
        match arg.get_char(j) {
          Some('a') => show_all = true
          Some('A') => almost_all = true
          Some('1') => ()
          _ => {
            return Ok({
              stdout: empty_bytes(),
              stderr: @utf8.encode("ls: invalid option\n").to_fixedarray(),
              exit_code: 2,
            })
          }
        }
        j = j + 1
      }
    } else {
      operands.push(arg)
    }
    i = i + 1
  }

  let follow = @types.PathFlags::default().set(@types.PathFlagsFlag::SYMLINK_FOLLOW)

  let mut out = ""
  let mut err = ""
  let mut exit_code : UInt = 0

  if operands.length() == 0 {
    match cwd_dir() {
      Ok(dir) => {
        match read_names(dir) {
          Ok(names) => out = append_names(out, names, show_all, almost_all)
          Err(code) => {
            err = err + "ls: .: " + error_text(code) + "\n"
            exit_code = 2
          }
        }
      }
      Err(code) => {
        err = err + "ls: .: " + error_text(code) + "\n"
        exit_code = 2
      }
    }
  } else {
    let files : Array[String] = []
    let dir_names : Array[String] = []
    let dir_handles : Array[@types.Descriptor] = []

    for operand in operands {
      match resolve(operand) {
        Ok(target) => {
          match target.0.open_at(
            follow,
            target.1,
            @types.OpenFlags::default().set(@types.OpenFlagsFlag::DIRECTORY),
            @types.DescriptorFlags::default().set(@types.DescriptorFlagsFlag::READ),
          ) {
            Ok(dir) => {
              dir_names.push(operand)
              dir_handles.push(dir)
            }
            Err(code) => {
              if code == @types.ErrorCode::NOT_DIRECTORY {
                files.push(operand)
              } else {
                err = err + "ls: " + operand + ": " + error_text(code) + "\n"
                exit_code = 2
              }
            }
          }
        }
        Err(code) => {
          err = err + "ls: " + operand + ": " + error_text(code) + "\n"
          exit_code = 2
        }
      }
    }

    for file in files {
      out = out + file + "\n"
    }
    let sections = files.length() + dir_names.length()
    if files.length() > 0 && dir_names.length() > 0 {
      out = out + "\n"
    }
    let mut k = 0
    while k < dir_names.length() {
      if sections > 1 {
        out = out + dir_names[k] + ":\n"
      }
      match read_names(dir_handles[k]) {
        Ok(names) => out = append_names(out, names, show_all, almost_all)
        Err(code) => {
          err = err + "ls: " + dir_names[k] + ": " + error_text(code) + "\n"
          exit_code = 2
        }
      }
      if k + 1 < dir_names.length() {
        out = out + "\n"
      }
      k = k + 1
    }
  }

  Ok({
    stdout: @utf8.encode(out).to_fixedarray(),
    stderr: @utf8.encode(err).to_fixedarray(),
    exit_code,
  })
}