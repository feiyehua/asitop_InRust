//! macOS route statistics expose 64-bit byte counters per interface index.
use libc::{self, IFF_LOOPBACK, IFF_UP, RTM_IFINFO2, if_msghdr2};
use std::{collections::BTreeMap, mem::size_of, ptr};

pub(super) type Counters = BTreeMap<u16, (u64, u64)>;

/// Query the variable-length routing table, retrying if interfaces changed during the read.
pub(super) fn counters() -> Option<Counters> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut buf = Vec::<u8>::new();
    for _ in 0..3 {
        let mut size = 0;
        // SAFETY: a null output buffer requests only the required byte count.
        if unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                ptr::null_mut(),
                &mut size,
                ptr::null_mut(),
                0,
            )
        } != 0
        {
            return None;
        }
        buf.resize(size, 0);
        // SAFETY: size describes writable bytes in buf and the kernel updates it on success.
        if unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                buf.as_mut_ptr().cast(),
                &mut size,
                ptr::null_mut(),
                0,
            )
        } == 0
        {
            return parse(buf.get(..size)?);
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOMEM) {
            return None;
        }
    }
    None
}

/// Walk length-prefixed messages without assuming alignment or a fixed record stride.
fn parse(mut bytes: &[u8]) -> Option<Counters> {
    let mut counters = Counters::new();
    while !bytes.is_empty() {
        let header = bytes.get(..4)?;
        let len = u16::from_ne_bytes([header[0], header[1]]) as usize;
        if len < 4 || len > bytes.len() {
            return None;
        }
        if i32::from(header[3]) == RTM_IFINFO2 {
            if len < size_of::<if_msghdr2>() {
                return None;
            }
            // SAFETY: the full numeric C header is inside this record. Alignment may vary.
            let msg = unsafe { bytes.as_ptr().cast::<if_msghdr2>().read_unaligned() };
            if msg.ifm_flags & (IFF_UP | IFF_LOOPBACK) == IFF_UP {
                counters.insert(
                    msg.ifm_index,
                    (msg.ifm_data.ifi_ibytes, msg.ifm_data.ifi_obytes),
                );
            }
        }
        bytes = &bytes[len..];
    }
    Some(counters)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Validate the actual Darwin ABI and reject truncated kernel records.
    #[test]
    fn route_messages() {
        assert!(counters().is_some());
        assert!(parse(&[0, 0, 5, 18]).is_none());
        assert!(parse(&[8, 0, 5, 18]).is_none());
        assert!(parse(&[4, 0, 5, 18]).is_none());
    }
}
