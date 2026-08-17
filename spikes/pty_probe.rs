use anyhow::{Context, Result, bail};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::{
    env,
    io::{Read, Write},
    sync::mpsc,
    thread,
    time::Duration,
};

fn main() -> Result<()> {
    let mut args = env::args().skip(1).peekable();
    let kill_after_ms = if args.peek().map(String::as_str) == Some("--kill-after-ms") {
        args.next();
        Some(
            args.next()
                .context("--kill-after-ms requires a number")?
                .parse::<u64>()
                .context("invalid --kill-after-ms value")?,
        )
    } else {
        None
    };
    let program = args.next().unwrap_or_else(|| "/bin/zsh".to_owned());
    let command_args: Vec<_> = args.collect();

    let pair = native_pty_system().openpty(PtySize {
        rows: 30,
        cols: 120,
        pixel_width: 0,
        pixel_height: 0,
    })?;
    let mut command = CommandBuilder::new(program);
    command.args(command_args);
    command.cwd(env::current_dir().context("failed to resolve current directory")?);
    let mut child = pair
        .slave
        .spawn_command(command)
        .context("failed to spawn PTY child")?;
    if let Some(delay_ms) = kill_after_ms {
        let mut killer = child.clone_killer();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(delay_ms));
            let _ = killer.kill();
        });
    }
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(32);

    let output = thread::spawn(move || -> std::io::Result<()> {
        let mut stdout = std::io::stdout().lock();
        let mut buffer = [0_u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    stdout.write_all(&buffer[..n])?;
                    stdout.flush()?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        Ok(())
    });
    let _input = thread::spawn(move || -> std::io::Result<()> {
        while let Ok(bytes) = rx.recv() {
            writer.write_all(&bytes)?;
            writer.flush()?;
        }
        Ok(())
    });

    let stdin_tx = tx.clone();
    let _stdin = thread::spawn(move || -> std::io::Result<()> {
        let mut input = [0_u8; 4096];
        loop {
            let n = std::io::stdin().read(&mut input)?;
            if n == 0 {
                break;
            }
            if stdin_tx.send(input[..n].to_vec()).is_err() {
                break;
            }
        }
        Ok(())
    });

    let status = child.wait()?;
    drop(tx);
    // A leitura de um TTY real pode permanecer bloqueada mesmo depois que o filho
    // encerra. O exit do filho e a fonte de verdade: nao aguardamos as threads de
    // entrada, que sao terminadas com o proprio processo do probe.
    output
        .join()
        .map_err(|_| anyhow::anyhow!("reader thread panicked"))??;
    thread::sleep(Duration::from_millis(10));
    let code = status.exit_code() as i32;
    eprintln!("\n[orq] process exited with code {code}");
    if code != 0 && kill_after_ms.is_none() {
        bail!("child returned non-zero status")
    }
    Ok(())
}
