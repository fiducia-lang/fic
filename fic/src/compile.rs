use std::path::Path;

pub fn compile_c_file(file: &Path, board: &String, _config: &String) -> Result<(), String> {
    let cpu = match board.as_str() {
        "qemu_virt_aarch64" => "cortex-a53",
        _ => "",
    };

    let sdk_env = std::env::var("MICROKIT_SDK");
    let sdk_dir = match sdk_env {
        Ok(ref value) => Path::new(value),
        Err(err) => match err {
            _ => {
                return Err(format!(
                    "Could not read MICROKIT_SDK environment variable: {err}"
                ))
            }
        },
    };

    let boards_path = sdk_dir.join("board");
    if !boards_path.exists() || !boards_path.is_dir() {
        return Err(format!(
            "Error: SDK directory '{}' does not have a 'board' sub-directory.",
            sdk_dir.display()
        ));
    }

    let board_path = boards_path.join(board).join(_config);
    if !board_path.exists() {
        return Err(format!(
            "Error: board path '{}' does not exist.",
            board_path.display()
        ));
    }

    if (std::process::Command::new("cc")
        .arg(format!("-mcpu={cpu}"))
        .arg("-mstrict-align")
        .arg("-nostdlib")
        .arg("-ffreestanding")
        .arg("-g")
        .arg("-Wall")
        .arg("-Wno-array-bounds")
        .arg("-Wno-unused-variable")
        .arg("-Wno-unused-function")
        .arg("-Werror")
        .arg(format!("-I{}/include", board_path.display()))
        .arg(format!("-DBOARD_{board}"))
        .arg(format!("{}", file.display()))
        .args([
            "-o",
            format!("build/{}.o", file.file_stem().unwrap().display()).as_str(),
        ])
        .spawn()
        .unwrap()
        .wait()
        .unwrap()
        .success())
    {
        if (std::process::Command::new("ld")
            .arg(format!("-L{}/lib", board_path.display()))
            .arg(format!("build/{}.o", file.file_stem().unwrap().display()).as_str())
            .arg("-lmicrokit")
            .arg("-Tmicrokit.ld")
            .args([
                "-o",
                format!("build/{}.elf", file.file_stem().unwrap().display()).as_str(),
            ])
            .spawn()
            .unwrap()
            .wait()
            .unwrap()
            .success())
        {
            return Ok(());
        }
        return Err(format!("Failed to link!"));
    }
    Err(format!("Failed to compile!"))
}
