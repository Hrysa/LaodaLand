use std::{io, process::Child};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        io::Write,
        mem::size_of_val,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{NetworkManagement::IpHelper::*, System::JobObjects::*};
    pub struct Group(OwnedHandle);
    impl Group {
        pub fn attach(child: &mut Child) -> io::Result<Self> {
            // The wrapper waits on stdin until assignment succeeds. No user code runs outside the job.
            unsafe {
                let h = CreateJobObjectW(null(), null());
                if h.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let group = Self(OwnedHandle::from_raw_handle(h));
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of_val(&info) as u32,
                ) == 0
                    || AssignProcessToJobObject(h, child.as_raw_handle()) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                child.stdin.take().unwrap().write_all(b"go\n")?;
                Ok(group)
            }
        }
        pub fn members(&self, _: bool) -> io::Result<Vec<u32>> {
            // Two DWORD counts followed by a variable-length ULONG_PTR array.
            let mut buf = vec![0usize; 128];
            loop {
                let ok = unsafe {
                    QueryInformationJobObject(
                        self.0.as_raw_handle(),
                        JobObjectBasicProcessIdList,
                        buf.as_mut_ptr().cast(),
                        size_of_val(buf.as_slice()) as u32,
                        null_mut(),
                    )
                };
                if ok != 0 {
                    let n = unsafe { *buf.as_ptr().cast::<u32>().add(1) } as usize;
                    return Ok(buf[8 / size_of::<usize>()..]
                        .iter()
                        .take(n)
                        .map(|p| *p as u32)
                        .collect());
                }
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(234) || buf.len() >= 65536 {
                    return Err(e);
                }
                buf.resize(buf.len() * 2, 0);
            }
        }
        pub fn names(&self, ids: &[u32]) -> Vec<String> {
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            };
            ids.iter()
                .take(128)
                .filter_map(|&pid| {
                    // Verify membership on the opened handle, not on the potentially recycled PID.
                    let mut buf = [0u16; 1024];
                    let mut size = buf.len() as u32;
                    unsafe {
                        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                        if h.is_null() {
                            return None;
                        }
                        let _owned = OwnedHandle::from_raw_handle(h);
                        let mut member = 0;
                        if IsProcessInJob(h, self.0.as_raw_handle(), &mut member) == 0
                            || member == 0
                            || QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) == 0
                        {
                            return None;
                        }
                    }
                    let path = String::from_utf16_lossy(&buf[..size as usize]);
                    Some(format!(
                        "{} ({pid})",
                        std::path::Path::new(&path).file_name()?.to_string_lossy()
                    ))
                })
                .collect()
        }
        pub fn stop(&self) -> io::Result<()> {
            if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
    pub fn ports(ids: &[u32]) -> Vec<u16> {
        let mut bytes = 0;
        unsafe { GetTcpTable2(null_mut(), &mut bytes, 0) };
        if bytes < 4 {
            return vec![];
        }
        let mut buf = vec![0u32; bytes.div_ceil(4) as usize];
        if unsafe { GetTcpTable2(buf.as_mut_ptr().cast(), &mut bytes, 0) } != 0 {
            return vec![];
        }
        // MIB_TCPROW2 is DWORD-aligned, with a DWORD row count before the first entry.
        let rows = buf[1..]
            .chunks_exact(size_of::<MIB_TCPROW2>() / 4)
            .take(buf[0] as usize);
        let mut ports: Vec<_> = rows
            .filter_map(|row| {
                let r = unsafe { &*row.as_ptr().cast::<MIB_TCPROW2>() };
                (r.dwState == 2 && ids.contains(&r.dwOwningPid))
                    .then(|| u16::from_be(r.dwLocalPort as u16))
            })
            .collect();
        ports.sort_unstable();
        ports.dedup();
        ports
    }
}
#[cfg(windows)]
pub use windows::*;

#[cfg(unix)]
pub struct Group(i32);
#[cfg(unix)]
impl Group {
    pub fn names(&self, _: &[u32]) -> Vec<String> {
        vec![]
    }
    pub fn attach(child: &mut Child) -> io::Result<Self> {
        Ok(Self(child.id() as i32))
    }
    pub fn members(&self, exited: bool) -> io::Result<Vec<u32>> {
        if !exited {
            return Ok(vec![self.0 as u32]);
        }
        if unsafe { libc::kill(-self.0, 0) } == 0 {
            return Ok(vec![self.0 as u32]);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ESRCH) {
            Ok(vec![])
        } else {
            Err(e)
        }
    }
    pub fn stop(&self) -> io::Result<()> {
        if unsafe { libc::kill(-self.0, libc::SIGKILL) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
#[cfg(unix)]
pub fn ports(_: &[u32]) -> Vec<u16> {
    vec![]
}
