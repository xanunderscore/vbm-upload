use std::{
    io::ErrorKind,
    ops::{Deref, DerefMut},
};

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::replay::classifier::ClassifierError;

pub struct ReplayParser<R> {
    pub stream: R,
    pub version: i32,
}

impl<R: AsyncRead + Unpin> ReplayParser<R> {
    pub fn new(stream: R) -> Self {
        Self { stream, version: 0 }
    }

    pub async fn next_operation(&mut self) -> std::io::Result<Option<[u8; 4]>> {
        let mut op = [0u8; 4];
        match self.stream.read_exact(&mut op).await {
            Ok(_) => Ok(Some(op)),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn read_length_encoded(&mut self) -> Result<usize, ClassifierError> {
        let mut result = 0usize;
        let mut buf = [0u8];

        let mut shift = 0;
        while shift < 4 * 7 {
            self.stream.read_exact(&mut buf).await?;

            result |= ((buf[0] & 0x7F) as usize) << shift;

            if buf[0] <= 0x7F {
                return Ok(result);
            }

            shift += 7;
        }

        self.stream.read_exact(&mut buf).await?;
        if buf[0] > 0b1111 {
            return Err(ClassifierError::ParseError("invalid int format".into()));
        }

        result |= (buf[0] as usize) << (4 * 7);
        Ok(result)
    }

    pub async fn read_string(&mut self) -> Result<String, ClassifierError> {
        let mut bytes = vec![0u8; self.read_length_encoded().await?];

        self.stream.read_exact(&mut bytes).await?;

        Ok(String::from_utf8_lossy_owned(bytes))
    }
}

impl<R> Deref for ReplayParser<R> {
    type Target = R;

    fn deref(&self) -> &Self::Target {
        &self.stream
    }
}

impl<R> DerefMut for ReplayParser<R> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.stream
    }
}
