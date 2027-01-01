//! Length-prefixed JSON used by the control pipe.

use std::{io, time::Duration};

use mypikpak_domain::limits::CONTROL_FRAME_MAX_BYTES;
use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Read one frame within a single deadline. Any error requires closing the stream.
// reuse-ignore: length-prefixed JSON decode of one frame; Connection::read adds shutdown cancellation around it
pub async fn read_frame<R, T>(reader: &mut R, timeout: Duration) -> io::Result<T>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    tokio::time::timeout(timeout, async {
        let length = reader.read_u32_le().await? as usize;
        if length > CONTROL_FRAME_MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "control frame too large",
            ));
        }
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes).await?;
        serde_json::from_slice(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "control frame timed out"))?
}

/// Write one bounded JSON frame.
// reuse-ignore: length-prefixed JSON encode of one frame; Connection::write adds shutdown cancellation around it
pub async fn write_frame<W, T>(writer: &mut W, frame: &T) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let bytes = serde_json::to_vec(frame).map_err(io::Error::other)?;
    if bytes.len() > CONTROL_FRAME_MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "control frame too large",
        ));
    }
    writer.write_u32_le(bytes.len() as u32).await?;
    writer.write_all(&bytes).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn frames_round_trip_and_reject_invalid_json() {
        let (mut client, mut server) = tokio::io::duplex(64);
        let value = serde_json::json!({"hello": "world"});
        let (written, read) = tokio::join!(
            write_frame(&mut client, &value),
            read_frame::<_, serde_json::Value>(&mut server, Duration::from_secs(1))
        );
        written.unwrap();
        assert_eq!(read.unwrap(), value);
        client.write_u32_le(1).await.unwrap();
        client.write_all(b"{").await.unwrap();
        assert_eq!(
            read_frame::<_, serde_json::Value>(&mut server, Duration::from_secs(1))
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
