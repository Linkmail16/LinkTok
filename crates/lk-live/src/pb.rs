pub struct Field<'a> {
    pub num: i32,
    pub value: Value<'a>,
}

pub enum Value<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed,
}

pub struct Message<'a>(Vec<Field<'a>>);

fn read_varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn read_field<'a>(data: &mut &'a [u8]) -> Option<Field<'a>> {
    let tag = read_varint(data)?;
    let num = (tag >> 3) as i32;
    if num <= 0 {
        return None;
    }
    let mut take = |len: usize| {
        let (head, rest) = data.split_at_checked(len)?;
        *data = rest;
        Some(head)
    };
    let value = match tag & 7 {
        0 => Value::Varint(read_varint(data)?),
        1 => take(8).map(|_| Value::Fixed)?,
        5 => take(4).map(|_| Value::Fixed)?,
        2 => {
            let len = usize::try_from(read_varint(data)?).ok()?;
            let (head, rest) = data.split_at_checked(len)?;
            *data = rest;
            Value::Bytes(head)
        }
        _ => return None,
    };
    Some(Field { num, value })
}

impl<'a> Message<'a> {
    pub fn parse(mut data: &'a [u8]) -> Self {
        let mut fields = Vec::new();
        while !data.is_empty() {
            let Some(field) = read_field(&mut data) else { break };
            fields.push(field);
        }
        Self(fields)
    }

    pub fn varint(&self, num: i32) -> u64 {
        self.0.iter().find_map(|f| if let (true, Value::Varint(v)) = (f.num == num, &f.value) { Some(*v) } else { None }).unwrap_or(0)
    }

    pub fn all(&self, num: i32) -> impl Iterator<Item = &'a [u8]> {
        self.0.iter().filter_map(move |f| if let (true, Value::Bytes(b)) = (f.num == num, &f.value) { Some(*b) } else { None })
    }

    pub fn bytes(&self, num: i32) -> &'a [u8] {
        self.all(num).next().unwrap_or_default()
    }

    pub fn text(&self, num: i32) -> String {
        String::from_utf8_lossy(self.bytes(num)).into_owned()
    }

    pub fn sub(&self, num: i32) -> Message<'a> {
        Message::parse(self.bytes(num))
    }
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    fn raw(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.0.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.0.push(v as u8);
    }

    pub fn varint(mut self, field: u32, v: u64) -> Self {
        self.raw(u64::from(field) << 3);
        self.raw(v);
        self
    }

    pub fn bytes(mut self, field: u32, b: &[u8]) -> Self {
        self.raw(u64::from(field) << 3 | 2);
        self.raw(b.len() as u64);
        self.0.extend_from_slice(b);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let inner = Writer::default().varint(1, 0).varint(2, u64::MAX).0;
        let data = Writer::default().varint(1, 300).bytes(7, "ñandú".as_bytes()).bytes(100, &inner).bytes(7, b"dos").0;
        let m = Message::parse(&data);
        assert_eq!(m.varint(1), 300);
        assert_eq!(m.text(7), "ñandú");
        assert_eq!(m.all(7).count(), 2);
        assert_eq!(m.sub(100).varint(2), u64::MAX);
        assert_eq!((m.varint(7), m.bytes(1), m.varint(55)), (0, &b""[..], 0));
    }

    #[test]
    fn broken_input_keeps_what_was_read() {
        let mut data = Writer::default().varint(1, 5).0;
        data.extend([0x0d, 1, 2, 3, 4, 0x11, 1, 2, 3, 4, 5, 6, 7, 8, 0x12, 0x7f, 1]);
        assert_eq!(Message::parse(&data).0.len(), 3);
        assert_eq!(Message::parse(&[0x80; 12]).0.len(), 0);
        assert_eq!(Message::parse(&[0x0b, 0x01]).0.len(), 0);
    }
}
