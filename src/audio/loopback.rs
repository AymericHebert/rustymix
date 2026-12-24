//! Windows process loopback (build 20348+). The completion callback only
//! wakes the MTA worker. All IAudioClient calls stay on that worker.
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_POINTER};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{BLOB, StructuredStorage::*};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, Interface, Owned, Ref, Result, implement};

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion(mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

pub fn activate(pid: u32, stopping: impl Fn() -> bool) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // Borrowed VT_BLOB. The API copies the parameters for asynchronous activation.
    let blob = BLOB { cbSize: size_of_val(&params) as u32, pBlobData: (&raw mut params).cast() };
    let pv = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 { blob },
                ..Default::default()
            }),
        },
    });
    let (tx, rx) = mpsc::channel();
    let callback: IActivateAudioInterfaceCompletionHandler = Completion(tx).into();
    unsafe {
        let op =
            ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*pv), &callback)?;
        for _ in 0..200 {
            if stopping() {
                return Err(E_ABORT.into());
            }
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(()) => {
                    let mut hr = HRESULT::default();
                    let mut object = None;
                    op.GetActivateResult(&mut hr, &mut object)?;
                    hr.ok()?;
                    return object.ok_or(E_POINTER)?.cast();
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            }
        }
    }
    Err(E_FAIL.into())
}

/// One snapshot per device scan while the beta is enabled. Never used from an audio callback.
pub fn parents() -> Result<HashMap<u32, u32>> {
    let mut result = HashMap::new();
    unsafe {
        let snapshot = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut item = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        Process32FirstW(*snapshot, &mut item)?;
        loop {
            result.insert(item.th32ProcessID, item.th32ParentProcessID);
            if let Err(e) = Process32NextW(*snapshot, &mut item) {
                if e.code() != windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult() {
                    return Err(e);
                }
                break;
            }
        }
    }
    Ok(result)
}
