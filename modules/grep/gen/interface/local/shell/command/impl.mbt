// Hand-written implementation of the generated `command` interface.
//
// Text grep over WASI-preopen files. Pattern dialect is MoonBit's regexp
// engine (Perl-like): `-E` and the default are the same engine, `-F` is a
// literal substring search. This differs from POSIX BRE/ERE and is documented
// in docs/05-compatibility.md.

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
    _ => "i/o error"
  }
}

fn fail(message : String, code : UInt) -> Result[CommandOutput, String] {
  Ok({
    stdout: empty_bytes(),
    stderr: @utf8.encode("grep: " + message + "\n").to_fixedarray(),
    exit_code: code,
  })
}

fn starts_with_dash(text : String) -> Bool {
  match text.get_char(0) {
    Some('-') => true
    _ => false
  }
}

fn read_file(dir : @types.Descriptor, path : String) -> Result[FixedArray[Byte], @types.ErrorCode] {
  let file = match dir.open_at(
    @types.PathFlags::default().set(@types.PathFlagsFlag::SYMLINK_FOLLOW),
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

fn decode(data : FixedArray[Byte]) -> String {
  @utf8.decode_lossy(Bytes::from_fixedarray(data).exact_view())
}

fn line_matches(
  regexes : Array[@regexp.Regexp],
  literals : Array[String],
  fixed : Bool,
  ignore_case : Bool,
  line : StringView,
) -> Bool {
  if fixed {
    let hay = if ignore_case { line.to_lower() } else { line }
    for literal in literals {
      let needle = if ignore_case { literal.to_lower() } else { literal }
      if hay.contains(needle) {
        return true
      }
    }
    false
  } else {
    for regex in regexes {
      match regex.match_(line) {
        Some(_) => return true
        None => ()
      }
    }
    false
  }
}

fn compile_regexes(patterns : Array[String], flags : String) -> Result[Array[@regexp.Regexp], String] {
  let out : Array[@regexp.Regexp] = []
  for pattern in patterns {
    let compiled = try {
      @regexp.compile(pattern, flags=flags)
    } catch {
      err => return Err(err.to_string())
    }
    out.push(compiled)
  }
  Ok(out)
}

///|
pub fn exec(args : Array[String], stdin : FixedArray[Byte]) -> Result[CommandOutput, String] {
  let mut ignore_case = false
  let mut invert = false
  let mut show_line_number = false
  let mut count_only = false
  let mut files_with_matches = false
  let mut quiet = false
  let mut no_filename = false
  let mut fixed = false
  let patterns : Array[String] = []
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
          Some('i') => ignore_case = true
          Some('v') => invert = true
          Some('n') => show_line_number = true
          Some('c') => count_only = true
          Some('l') => files_with_matches = true
          Some('q') => quiet = true
          Some('h') => no_filename = true
          Some('F') => fixed = true
          Some('E') => fixed = false
          Some('e') => {
            if j + 1 < arg.length() {
              patterns.push(arg.substring(start=j + 1))
            } else {
              i = i + 1
              if i >= args.length() {
                return fail("option requires an argument -- 'e'", 2)
              }
              patterns.push(args[i])
            }
            j = arg.length()
          }
          _ => return fail("invalid option", 2)
        }
        j = j + 1
      }
    } else {
      operands.push(arg)
    }
    i = i + 1
  }

  let files : Array[String] = []
  if patterns.length() == 0 {
    if operands.length() == 0 {
      return fail("no pattern", 2)
    }
    patterns.push(operands[0])
    for k = 1; k < operands.length(); k = k + 1 {
      files.push(operands[k])
    }
  } else {
    for operand in operands {
      files.push(operand)
    }
  }

  let flags = if ignore_case { "i" } else { "" }
  let regexes : Array[@regexp.Regexp] = if fixed {
    []
  } else {
    match compile_regexes(patterns, flags) {
      Ok(compiled) => compiled
      Err(message) => return fail(message, 2)
    }
  }

  let multi = files.length() > 1
  let show_filename = multi && not(no_filename) && not(files_with_matches)

  let mut out = ""
  let mut err = ""
  let mut selected_any = false
  let mut had_error = false

  let read_source = fn(name : String, data : FixedArray[Byte]) -> Unit {
    let text = decode(data)
    let lines : Array[StringView] = []
    for part in text.split("\n") {
      lines.push(part)
    }
    if lines.length() > 0 && lines[lines.length() - 1].length() == 0 {
      lines.pop() |> ignore
    }

    let mut count : UInt = 0
    let mut matched_file = false
    let mut index = 0
    while index < lines.length() {
      index = index + 1
      let line = lines[index - 1].trim_end(chars="\r")
      let hit = line_matches(regexes, patterns, fixed, ignore_case, line)
      let selected = if invert { not(hit) } else { hit }
      if selected {
        selected_any = true
        matched_file = true
        if quiet {
          return
        }
        if files_with_matches {
          break
        }
        if count_only {
          count = count + 1
        } else {
          if show_filename {
            out = out + name + ":"
          }
          if show_line_number {
            out = out + index.to_string() + ":"
          }
          out = out + line.to_owned() + "\n"
        }
      }
    }

    if files_with_matches {
      if matched_file {
        out = out + name + "\n"
      }
    } else if count_only {
      if show_filename {
        out = out + name + ":"
      }
      out = out + count.to_string() + "\n"
    }
  }

  if files.length() == 0 {
    read_source("(standard input)", stdin)
  } else {
    for file in files {
      match resolve(file) {
        Ok(target) => {
          match read_file(target.0, target.1) {
            Ok(data) => read_source(file, data)
            Err(code) => {
              err = err + "grep: " + file + ": " + error_text(code) + "\n"
              had_error = true
            }
          }
        }
        Err(code) => {
          err = err + "grep: " + file + ": " + error_text(code) + "\n"
          had_error = true
        }
      }
    }
  }

  if quiet && selected_any {
    return Ok({ stdout: empty_bytes(), stderr: empty_bytes(), exit_code: 0 })
  }

  let exit_code : UInt = if had_error {
    2
  } else if selected_any {
    0
  } else {
    1
  }

  Ok({
    stdout: @utf8.encode(out).to_fixedarray(),
    stderr: @utf8.encode(err).to_fixedarray(),
    exit_code,
  })
}