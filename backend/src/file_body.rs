use actix_web::{
    body::{BodySize, MessageBody},
    web::Bytes,
};
use std::{
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, ReadBuf};

pub struct FileBody {
    pub file: tokio::fs::File,
    pub len: u64,
    remaining: u64,
}
impl FileBody {
    pub fn new(file: tokio::fs::File, len: u64) -> Self {
        Self {
            file,
            len,
            remaining: len,
        }
    }
}
impl MessageBody for FileBody {
    type Error = std::io::Error;
    fn size(&self) -> BodySize {
        BodySize::Sized(self.len)
    }
    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Bytes, Self::Error>>> {
        if self.remaining == 0 {
            return Poll::Ready(None);
        }
        let capacity = self.remaining.min(64 * 1024) as usize;
        let mut buffer = [0u8; 64 * 1024];
        let mut read = ReadBuf::new(&mut buffer[..capacity]);
        match Pin::new(&mut self.file).poll_read(cx, &mut read) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Some(Err(error))),
            Poll::Ready(Ok(())) if read.filled().is_empty() => {
                Poll::Ready(Some(Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "photo truncated during transfer",
                ))))
            }
            Poll::Ready(Ok(())) => {
                self.remaining -= read.filled().len() as u64;
                Poll::Ready(Some(Ok(Bytes::copy_from_slice(read.filled()))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn streams_only_the_declared_length_across_chunks() {
        let path = std::env::temp_dir().join(format!("pv-stream-{}", uuid::Uuid::new_v4()));
        let bytes: Vec<u8> = (0..150000).map(|i| (i % 251) as u8).collect();
        tokio::fs::write(&path, &bytes).await.unwrap();
        let file = tokio::fs::File::open(&path).await.unwrap();
        let data = actix_web::body::to_bytes(FileBody::new(file, 120000)).await.unwrap();
        assert_eq!(&data[..], &bytes[..120000]);
        let file = tokio::fs::File::open(&path).await.unwrap();
        assert!(actix_web::body::to_bytes(FileBody::new(file, 160000)).await.is_err());
        tokio::fs::remove_file(path).await.unwrap();
    }
}
