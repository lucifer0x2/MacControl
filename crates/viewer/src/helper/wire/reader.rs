//! Reads fields off the front of a message.

use macremote_proto::{DecodeError, Name, MAX_NAME_LEN};

pub(super) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        let (head, rest) = self.0.split_at_checked(count).ok_or(DecodeError::Truncated)?;
        self.0 = rest;
        Ok(head)
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        Ok(self.bytes(N)?.try_into().expect("as many as asked for"))
    }

    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.array::<1>()?[0])
    }

    pub fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub fn flag(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError::BadValue("flag")),
        }
    }

    pub fn name(&mut self) -> Result<Name, DecodeError> {
        let length = self.u16()?.into();
        if length > MAX_NAME_LEN {
            return Err(DecodeError::BadValue("name length"));
        }
        let text = std::str::from_utf8(self.bytes(length)?).map_err(|_| DecodeError::BadValue("name"))?;
        Ok(Name::new(text))
    }

    /// Nothing may be left.
    pub fn end<T>(self, value: T) -> Result<T, DecodeError> {
        match self.0.len() {
            0 => Ok(value),
            count => Err(DecodeError::TrailingBytes(count)),
        }
    }
}

pub(super) fn put_name(name: &Name, out: &mut Vec<u8>) {
    let bytes = name.as_str().as_bytes();
    out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(bytes);
}
