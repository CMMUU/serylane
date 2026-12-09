//! Protected local IPC. The client never loads application configuration.
use crate::mcp_contract::MAX_FRAME;
use std::io;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

pub async fn read_frame(reader: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Option<Vec<u8>>> {
    let mut frame = Vec::new();
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return if frame.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let len = chunk
            .iter()
            .position(|&b| b == b'\n')
            .map_or(chunk.len(), |i| i + 1);
        if frame.len() + len > MAX_FRAME {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let done = chunk[len - 1] == b'\n';
        frame.extend_from_slice(&chunk[..len]);
        reader.consume(len);
        if done {
            return Ok(Some(frame));
        }
    }
}
pub async fn write_frame(
    writer: &mut (impl AsyncWrite + Unpin),
    value: &impl serde::Serialize,
) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| io::ErrorKind::InvalidData)?;
    if bytes.len() >= MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    bytes.push(b'\n');
    writer.write_all(&bytes).await?;
    writer.flush().await
}

#[cfg(unix)]
mod os {
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
    use std::{fs, io, path::PathBuf};
    use tokio::net::{UnixListener, UnixStream};
    fn uid() -> u32 {
        unsafe { libc::geteuid() }
    }
    fn directory() -> PathBuf {
        PathBuf::from(format!("/tmp/serylane-mcp-{}", uid()))
    }
    fn verify_directory(create: bool) -> io::Result<PathBuf> {
        if uid() == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let dir = directory();
        if create {
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e),
            }
        }
        let meta = fs::symlink_metadata(&dir)?;
        if !meta.file_type().is_dir() || meta.uid() != uid() || meta.mode() & 0o777 != 0o700 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(dir)
    }
    fn check_peer(stream: &UnixStream) -> io::Result<()> {
        if stream.peer_cred()?.uid() != uid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    pub type Client = UnixStream;
    pub async fn connect() -> io::Result<Client> {
        let path = verify_directory(false)?.join("owner.sock");
        let meta = fs::symlink_metadata(&path)?;
        if !meta.file_type().is_socket() || meta.uid() != uid() || meta.mode() & 0o777 != 0o600 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let stream = UnixStream::connect(path).await?;
        check_peer(&stream)?;
        Ok(stream)
    }
    pub struct Listener {
        inner: UnixListener,
        path: PathBuf,
    }
    impl Listener {
        pub async fn bind() -> io::Result<Self> {
            let path = verify_directory(true)?.join("owner.sock");
            // The Tauri single-instance plugin precedes this creation. Never
            // unlink a live owner, and do not follow a substituted symlink.
            if let Ok(meta) = fs::symlink_metadata(&path) {
                if !meta.file_type().is_socket() || meta.uid() != uid() {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                match UnixStream::connect(&path).await {
                    Ok(_) => return Err(io::ErrorKind::AddrInUse.into()),
                    Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                        fs::remove_file(&path)?
                    }
                    Err(e) => return Err(e),
                }
            }
            let inner = UnixListener::bind(&path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            Ok(Self { inner, path })
        }
        pub async fn accept(&mut self) -> io::Result<UnixStream> {
            let (stream, _) = self.inner.accept().await?;
            check_peer(&stream)?;
            Ok(stream)
        }
    }
    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(windows)]
mod os {
    use std::{io, mem, ptr};
    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree, HANDLE},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            },
            GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        },
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    };
    fn sid_for(process: HANDLE) -> io::Result<String> {
        unsafe {
            let mut token: HANDLE = ptr::null_mut();
            if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            struct Token(HANDLE);
            impl Drop for Token {
                fn drop(&mut self) {
                    unsafe {
                        CloseHandle(self.0);
                    }
                }
            }
            let _token = Token(token);
            let mut size = 0;
            GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut buf = vec![0usize; (size as usize).div_ceil(mem::size_of::<usize>())];
            if GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size, &mut size) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let user = &*buf.as_ptr().cast::<TOKEN_USER>();
            let mut text = ptr::null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
                return Err(io::Error::last_os_error());
            }
            let len = (0..).find(|i| *text.add(*i) == 0).unwrap_or(0);
            let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            Ok(result)
        }
    }
    fn identity() -> io::Result<(String, u32)> {
        let mut session = 0;
        if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((sid_for(unsafe { GetCurrentProcess() })?, session))
    }
    fn pipe_path(sid: &str, session: u32) -> String {
        format!(r"\\.\pipe\serylane-mcp-v1-{sid}-{session}")
    }
    fn same_principal(pid: u32, expected: u32, sid: &str) -> io::Result<()> {
        let mut session = 0;
        if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0 || session != expected {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let principal = sid_for(process);
        unsafe {
            CloseHandle(process);
        }
        if principal? != sid {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    fn create(sid: &str, session: u32, first: bool) -> io::Result<NamedPipeServer> {
        // Restricted to the owner's SID; no world/guest/remote access.
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut sd = ptr::null_mut();
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut sd,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let mut attributes = SECURITY_ATTRIBUTES {
                nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            let server = ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(
                    pipe_path(sid, session),
                    (&mut attributes as *mut SECURITY_ATTRIBUTES).cast(),
                );
            LocalFree(sd);
            server
        }
    }
    pub type Client = NamedPipeClient;
    pub async fn connect() -> io::Result<Client> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
        let (sid, session) = identity()?;
        use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
        let stream = ClientOptions::new()
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(pipe_path(&sid, session))?;
        let mut pid = 0;
        if unsafe { GetNamedPipeServerProcessId(stream.as_raw_handle().cast(), &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        same_principal(pid, session, &sid)?;
        Ok(stream)
    }
    pub struct Listener {
        pending: NamedPipeServer,
        sid: String,
        session: u32,
    }
    impl Listener {
        pub async fn bind() -> io::Result<Self> {
            let (sid, session) = identity()?;
            Ok(Self {
                pending: create(&sid, session, true)?,
                sid,
                session,
            })
        }
        pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;
            self.pending.connect().await?;
            let next = create(&self.sid, self.session, false)?;
            let connected = mem::replace(&mut self.pending, next);
            let mut pid = 0;
            if unsafe { GetNamedPipeClientProcessId(connected.as_raw_handle().cast(), &mut pid) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
            same_principal(pid, self.session, &self.sid)?;
            Ok(connected)
        }
    }
}
pub use os::{connect, Client, Listener};
