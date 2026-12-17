//! Small macros for the kernel and agents: `macos_proc_protect!` (exit when the parent closes
//! stdin, macOS), `has_sudo_priv!` and `ensure_sudo_priv!` (root check, Unix).

#[macro_export]
macro_rules! macos_proc_protect {
    () => {{
        #[cfg(target_os = "macos")]
        {
            ::tokio::spawn(async {
                use ::tokio::io::AsyncReadExt;
                let mut std_in = ::tokio::io::stdin();
                let mut buf = [0; 1];
                if let Ok(0) = std_in.read(&mut buf).await {
                    ::std::process::exit(0);
                }
            });
        }
    }};
}

#[cfg(unix)]
#[macro_export]
macro_rules! has_sudo_priv {
    () => {{
        // SAFETY: `libc::geteuid` takes no arguments and touches no Rust memory or state.
        unsafe { ::libc::geteuid() } == 0;
    }};
}

#[cfg(unix)]
#[macro_export]
macro_rules! ensure_sudo_priv {
    () => {
        if !$crate::has_sudo_priv!() {
            return Err(Error::Custom(
                "Sudo privileges are required to perform this operation.".into(),
            )
            .into());
        }
    };
}
