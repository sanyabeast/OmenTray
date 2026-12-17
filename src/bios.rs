//! HP WMI BIOS interface (root\wmi, class hpqBIntM). Must be used from the thread that created it.

use windows::Win32::Foundation::RPC_E_TOO_LATE;
use windows::Win32::System::Com::*;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::*;
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, IUnknown, Interface, PCWSTR, w};

pub type Result<T> = std::result::Result<T, String>;

/// The highest fan levels ever sent, the fans' full speed here (6000 / 6300 RPM). Owners report that asking 8BAB for
/// 100 can lock the embedded controller until a restart, so this holds even if a mode or a curve asks for more.
pub const MAX_LEVELS: (u8, u8) = (60, 63);

/// Levels as they may go to the BIOS.
pub fn safe_levels(cpu: u8, gpu: u8) -> (u8, u8) {
    (cpu.min(MAX_LEVELS.0), gpu.min(MAX_LEVELS.1))
}

/// The only commands this program ever sends. All were verified on board 8BAB.
pub trait Bios {
    /// 0x10: fan count. Also arms manual fan control for about 120 s.
    fn arm_manual(&mut self) -> Result<()>;
    /// 0x2E: fan levels in hundreds of RPM, 0 = automatic.
    fn set_levels(&mut self, cpu: u8, gpu: u8) -> Result<()>;
    /// 0x1A: firmware thermal mode Default.
    fn set_default_mode(&mut self) -> Result<()>;
    /// 0x22: GPU power, [custom TGP, PPAB, D-state, peak temperature].
    fn set_gpu_power(&mut self, data: [u8; 4]) -> Result<()>;
    /// 0x21
    fn gpu_power(&mut self) -> Result<[u8; 4]>;
    /// 0x2D: current fan levels in hundreds of RPM.
    fn levels(&mut self) -> Result<(u8, u8)>;
    /// 0x23: a slow BIOS temperature sensor, not the CPU core temperature.
    fn sensor(&mut self) -> Result<u8>;
}

pub struct WmiBios {
    services: IWbemServices,
    data_class: IWbemClassObject,
    method_class: IWbemClassObject,
}

pub(crate) fn err(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

fn get_class(services: &IWbemServices, name: &str) -> Result<IWbemClassObject> {
    let mut class = None;
    unsafe { services.GetObject(&BSTR::from(name), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut class), None) }
        .map_err(err(name))?;
    class.ok_or_else(|| format!("{name}: not found"))
}

fn put(obj: &IWbemClassObject, name: PCWSTR, value: &VARIANT) -> Result<()> {
    unsafe { obj.Put(name, 0, value, 0) }.map_err(err("Put"))
}

fn get(obj: &IWbemClassObject, name: PCWSTR) -> Result<VARIANT> {
    let mut value = VARIANT::default();
    unsafe { obj.Get(name, 0, &mut value, None, None) }.map_err(err("Get"))?;
    Ok(value)
}

fn bytes(data: &[u8]) -> Result<VARIANT> {
    unsafe { InitVariantFromBuffer(data.as_ptr().cast(), data.len() as u32) }.map_err(err("InitVariantFromBuffer"))
}

/// Connects the calling thread to a WMI namespace.
pub(crate) fn connect(namespace: &str) -> Result<IWbemServices> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(err("CoInitializeEx"))?;
        if let Err(e) = CoInitializeSecurity(
            None, -1, None, None, RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE, None,
        ) && e.code() != RPC_E_TOO_LATE
        {
            return Err(err("CoInitializeSecurity")(e));
        }
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(err("WbemLocator"))?;
        let none = BSTR::new();
        let services = locator
            .ConnectServer(&BSTR::from(namespace), &none, &none, &none, 0, &none, None)
            .map_err(err("ConnectServer"))?;
        allow_calls(&services)?;
        Ok(services)
    }
}

/// WMI refuses calls on its objects until they carry the caller's identity.
pub(crate) fn allow_calls(object: &impl Interface) -> Result<()> {
    unsafe {
        CoSetProxyBlanket(
            &object.cast::<IUnknown>().map_err(err("cast"))?, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None,
            RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE,
        )
    }
    .map_err(err("CoSetProxyBlanket"))
}

impl WmiBios {
    pub fn new() -> Result<Self> {
        let services = connect("root\\wmi")?;
        Ok(Self {
            data_class: get_class(&services, "hpqBDataIn")?,
            method_class: get_class(&services, "hpqBIntM")?,
            services,
        })
    }

    fn call(&self, kind: i32, payload: [u8; 4], out_size: u32) -> Result<Vec<u8>> {
        self.call_inner(kind, payload, out_size).map_err(|e| format!("BIOS 0x{kind:02X}: {e}"))
    }

    fn call_inner(&self, kind: i32, payload: [u8; 4], out_size: u32) -> Result<Vec<u8>> {
        let method = BSTR::from(format!("hpqBIOSInt{out_size}"));
        unsafe {
            let data = self.data_class.SpawnInstance(0).map_err(err("SpawnInstance"))?;
            put(&data, w!("Sign"), &bytes(b"SECU")?)?;
            put(&data, w!("Command"), &VARIANT::from(0x20008i32))?;
            put(&data, w!("CommandType"), &VARIANT::from(kind))?;
            put(&data, w!("Size"), &VARIANT::from(payload.len() as i32))?;
            put(&data, w!("hpqBData"), &bytes(&payload)?)?;

            let mut signature = None;
            self.method_class
                .GetMethod(PCWSTR(method.as_ptr()), 0, &mut signature, std::ptr::null_mut())
                .map_err(err("GetMethod"))?;
            let args = signature.ok_or("no method signature")?.SpawnInstance(0).map_err(err("SpawnInstance"))?;
            put(&args, w!("InData"), &VARIANT::from(data.cast::<IUnknown>().map_err(err("cast"))?))?;

            let path = BSTR::from(r#"hpqBIntM.InstanceName="ACPI\\PNP0C14\\0_0""#);
            let mut result = None;
            self.services
                .ExecMethod(&path, &method, WBEM_GENERIC_FLAG_TYPE(0), None, &args, Some(&mut result), None)
                .map_err(err("ExecMethod"))?;
            let out = get(&result.ok_or("no result")?, w!("OutData"))?;
            let out: IWbemClassObject =
                IUnknown::try_from(&out).and_then(|u| u.cast()).map_err(err("OutData"))?;

            let code = VariantToInt32(&get(&out, w!("rwReturnCode"))?).map_err(err("rwReturnCode"))?;
            if code != 0 {
                return Err(format!("return code {code}"));
            }
            let mut buffer = vec![0u8; out_size as usize];
            if out_size > 0 {
                VariantToBuffer(&get(&out, w!("Data"))?, buffer.as_mut_ptr().cast(), out_size).map_err(err("Data"))?;
            }
            Ok(buffer)
        }
    }
}

impl Bios for WmiBios {
    fn arm_manual(&mut self) -> Result<()> {
        self.call(0x10, [0; 4], 4).map(|_| ())
    }
    fn set_levels(&mut self, cpu: u8, gpu: u8) -> Result<()> {
        let (cpu, gpu) = safe_levels(cpu, gpu);
        self.call(0x2E, [cpu, gpu, 0, 0], 0).map(|_| ())
    }
    fn set_default_mode(&mut self) -> Result<()> {
        self.call(0x1A, [0xFF, 0x30, 0, 0], 0).map(|_| ())
    }
    fn set_gpu_power(&mut self, data: [u8; 4]) -> Result<()> {
        self.call(0x22, data, 0).map(|_| ())
    }
    fn gpu_power(&mut self) -> Result<[u8; 4]> {
        let d = self.call(0x21, [0; 4], 4)?;
        Ok([d[0], d[1], d[2], d[3]])
    }
    fn levels(&mut self) -> Result<(u8, u8)> {
        let d = self.call(0x2D, [0; 4], 128)?;
        Ok((d[0], d[1]))
    }
    fn sensor(&mut self) -> Result<u8> {
        Ok(self.call(0x23, [1, 0, 0, 0], 4)?[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_never_pass_full_speed() {
        assert_eq!(safe_levels(0, 0), (0, 0)); // automatic stays automatic
        assert_eq!(safe_levels(23, 26), (23, 26));
        assert_eq!(safe_levels(60, 63), (60, 63));
        assert_eq!(safe_levels(100, 100), (60, 63));
        assert_eq!(safe_levels(255, 64), (60, 63));
    }
}
