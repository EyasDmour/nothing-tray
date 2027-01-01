//! Paired device lookup and the RFCOMM socket.

use std::mem::size_of;
use std::sync::Once;
use std::time::Duration;

use windows::core::{Result, GUID, PCWSTR};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice, AF_BTH,
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BTHPROTO_RFCOMM, SOCKADDR_BTH,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Networking::WinSock::{
    closesocket, connect, recv, send, socket, WSAEnumNetworkEvents, WSAEventSelect, WSAGetLastError,
    WSAStartup, FD_CLOSE, FD_READ, SEND_RECV_FLAGS, SOCKADDR, SOCKET, SOCK_STREAM, WSADATA, WSAEVENT,
    WSAEWOULDBLOCK, WSANETWORKEVENTS,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

use crate::device_filter::Device;
use crate::protocol::SERVICE_UUID;

pub fn paired_devices() -> Vec<Device> {
    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnConnected: true.into(),
        ..Default::default()
    };
    let mut info =
        BLUETOOTH_DEVICE_INFO { dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
    let mut devices = vec![];
    unsafe {
        // Also fails when Bluetooth is off or nothing is paired.
        let Ok(find) = BluetoothFindFirstDevice(&search, &mut info) else { return devices };
        loop {
            let length = info.szName.iter().position(|c| *c == 0).unwrap_or(info.szName.len());
            devices.push(Device {
                name: String::from_utf16_lossy(&info.szName[..length]),
                address: info.Address.Anonymous.ullLong,
                connected: info.fConnected.as_bool(),
            });
            if BluetoothFindNextDevice(find, &mut info).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(find);
    }
    devices
}

/// An auto-reset Windows event.
pub struct Signal(HANDLE);

// SAFETY: event handles may be used from any thread.
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}

impl Signal {
    pub fn new() -> Result<Self> {
        unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.map(Signal)
    }

    pub fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub enum Wait {
    Data(Vec<u8>),
    Woken,
    TimedOut,
    Closed,
}

/// An open RFCOMM connection. Dropping it closes the socket.
pub struct Link {
    socket: SOCKET,
    readable: Signal,
}

impl Link {
    /// Blocks until Windows connects or gives up. Errors are Winsock codes.
    pub fn open(address: u64) -> std::result::Result<Link, i32> {
        static WINSOCK: Once = Once::new();
        WINSOCK.call_once(|| {
            // A failure surfaces as an error from `socket` below.
            unsafe { WSAStartup(0x0202, &mut WSADATA::default()) };
        });
        let readable = Signal::new().map_err(|e| e.code().0)?;
        unsafe {
            let socket = socket(AF_BTH.into(), SOCK_STREAM, BTHPROTO_RFCOMM as i32)
                .map_err(|_| WSAGetLastError().0)?;
            let link = Link { socket, readable };
            // Port 0 makes Windows look up the channel from the service UUID.
            let remote = SOCKADDR_BTH {
                addressFamily: AF_BTH,
                btAddr: address,
                serviceClassId: GUID::from_u128(SERVICE_UUID),
                port: 0,
            };
            if connect(socket, (&raw const remote).cast::<SOCKADDR>(), size_of::<SOCKADDR_BTH>() as i32) != 0
                || WSAEventSelect(socket, Some(link.event()), (FD_READ | FD_CLOSE) as i32) != 0
            {
                return Err(WSAGetLastError().0);
            }
            Ok(link)
        }
    }

    pub fn send(&self, data: &[u8]) -> bool {
        unsafe { send(self.socket, data, SEND_RECV_FLAGS(0)) == data.len() as i32 }
    }

    /// Waits for data, `wake`, or the timeout, whichever comes first.
    ///
    /// Uses events because a socket whose `SO_RCVTIMEO` expires can't be used again.
    pub fn wait(&self, timeout: Duration, wake: &Signal) -> Wait {
        const WAKE: u32 = WAIT_OBJECT_0.0;
        const READABLE: u32 = WAIT_OBJECT_0.0 + 1;
        // Rounded up so a wait never ends just before its deadline.
        let millis = timeout.as_millis() as u32 + 1;
        match unsafe { WaitForMultipleObjects(&[wake.0, self.readable.0], false, millis) } {
            result if result.0 == WAKE => Wait::Woken,
            result if result.0 == READABLE => self.read(),
            WAIT_TIMEOUT => Wait::TimedOut,
            _ => Wait::Closed,
        }
    }

    fn read(&self) -> Wait {
        let mut events = WSANETWORKEVENTS::default();
        if unsafe { WSAEnumNetworkEvents(self.socket, self.event(), &mut events) } != 0
            || events.lNetworkEvents & FD_CLOSE as i32 != 0
        {
            return Wait::Closed;
        }
        let mut data = vec![];
        let mut chunk = [0; 1024];
        loop {
            match unsafe { recv(self.socket, &mut chunk, SEND_RECV_FLAGS(0)) } {
                n @ 1.. => data.extend_from_slice(&chunk[..n as usize]),
                -1 if unsafe { WSAGetLastError() } == WSAEWOULDBLOCK => break,
                _ => return Wait::Closed,
            }
        }
        Wait::Data(data)
    }

    fn event(&self) -> WSAEVENT {
        WSAEVENT(self.readable.0 .0 as isize)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        unsafe { closesocket(self.socket) };
    }
}
