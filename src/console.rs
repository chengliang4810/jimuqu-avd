use anyhow::{Result, ensure};
use std::{env, io, path::PathBuf, process::Command};

fn openssh() -> Result<PathBuf> {
    let paths = env::var_os("PATH").unwrap_or_default();
    let mut git_ssh = None;
    for dir in env::split_paths(&paths).filter(|p| p.is_absolute()) {
        let ssh = dir.join(format!("ssh{}", env::consts::EXE_SUFFIX));
        if ssh.is_file() {
            return Ok(ssh);
        }
        if cfg!(windows)
            && dir.join("git.exe").is_file()
            && let Some(git) = dir.parent()
        {
            let candidate = git.join("usr/bin/ssh.exe");
            if candidate.is_file() {
                git_ssh = Some(candidate)
            }
        }
    }
    git_ssh.ok_or_else(|| {
        anyhow::anyhow!("未找到 OpenSSH 客户端。Windows 也可使用 Git for Windows 自带的 SSH。")
    })
}

pub fn ssh_proxy() -> Result<()> {
    let ssh = openssh()?;
    println!("输入 SSH 用户和主机，例如 user@host（端口 22）");
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let destination = line.trim();
    ensure!(
        regex::Regex::new(r"^[A-Za-z0-9_][A-Za-z0-9_.-]*@[A-Za-z0-9][A-Za-z0-9.-]*$")?
            .is_match(destination),
        "请使用 用户名@主机名 或 用户名@IPv4 地址"
    );
    println!("登录后保持此窗口开启，按 Ctrl+C 断开。");
    println!("AVD 外部代理地址  socks5://127.0.0.1:19879");
    let status = Command::new(ssh)
        .args([
            "-N",
            "-T",
            "-a",
            "-x",
            "-D",
            "127.0.0.1:19879",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ServerAliveInterval=30",
            "-o",
            "ServerAliveCountMax=3",
            "-o",
            "ConnectTimeout=15",
            "-p",
            "22",
            destination,
        ])
        .env_remove("AVD_PASSWORD")
        .status()?;
    ensure!(status.success(), "SSH 隧道已关闭");
    Ok(())
}
