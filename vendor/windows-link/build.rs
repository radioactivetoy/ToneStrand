//! ToneStrand's change to windows-link: on the GNU toolchain, ask for the import libraries that the plain declarations
//! in src/lib.rs need. They are the ones rustup's self-contained MinGW folder carries (lib/self-contained/lib*.a).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let gnu_windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|v| v == "windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|v| v == "gnu")
        && std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|v| v != "x86");
    if !gnu_windows {
        return;
    }
    for lib in LIBS {
        println!("cargo:rustc-link-lib={lib}");
    }
}

/// Every import library of rustup's MinGW folder that a Windows API crate here can need (not the C runtime ones).
const LIBS: &[&str] = &[
    "advapi32", "bcrypt", "comctl32", "comdlg32", "credui", "crypt32", "dbghelp", "gdi32", "imagehlp", "iphlpapi", "kernel32",
    "msimg32", "ntdll", "odbc32", "ole32", "oleaut32", "opengl32", "psapi", "rpcrt4", "secur32", "setupapi", "shell32",
    "synchronization", "user32", "userenv", "uuid", "winhttp", "winmm", "winspool", "ws2_32", "wsock32",
];
