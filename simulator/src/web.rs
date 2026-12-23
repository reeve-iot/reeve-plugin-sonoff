use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use crate::Shared;
use crate::device::Outcome;

pub fn serve(server: &TcpListener, shared: &Shared) {
    for connection in server.incoming() {
        if shared.stopped() {
            return;
        }
        if let Ok(connection) = connection {
            let _ = answer(connection, shared);
        }
    }
}

fn answer(mut connection: TcpStream, shared: &Shared) -> std::io::Result<()> {
    connection.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(connection.try_clone()?);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        if header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;

    let command = request.strip_prefix("POST /zeroconf/").and_then(|rest| rest.split(' ').next());
    let before = shared.sequence();
    let outcome = match command {
        Some(command) => shared.device.lock().unwrap().handle(command, &String::from_utf8_lossy(&body)),
        None => Outcome::NotFound,
    };
    shared.handled.notify_all();
    shared.wait_for_the_release();
    match outcome {
        Outcome::Json(answer) => {
            let answer = answer.to_string();
            write!(
                connection,
                "HTTP/1.1 200 OK\r\nServer: openresty\r\nContent-Type: application/json; charset=utf-8\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            )?;
        }
        Outcome::NotFound => {
            write!(connection, "HTTP/1.1 404 Not Found\r\nServer: SONOFF\r\n\r\n")?;
            reader.read_to_end(&mut body)?;
        }
    }
    if shared.sequence() != before {
        shared.announce();
    }
    Ok(())
}
