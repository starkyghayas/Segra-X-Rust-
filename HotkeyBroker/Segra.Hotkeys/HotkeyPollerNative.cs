using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace Segra.Hotkeys;

/// <summary>Managed owner and low-rate key-state adapter for the Rust hotkey state machine.</summary>
internal sealed class HotkeyPollerNative : IDisposable
{
    private readonly object _sync = new();
    private readonly HotkeyPollerHandle _handle = HotkeyPollerHandle.Create();
    private int[] _keys = [];

    public void SetBindings(IReadOnlyList<KeyBinding> bindings, Func<int, bool> isKeyDown)
    {
        var active = bindings.Where(binding => binding.Keys.Length > 0).ToArray();
        var ids = new int[active.Length];
        var offsets = new int[active.Length + 1];
        var keys = new List<int>();

        for (int index = 0; index < active.Length; index++)
        {
            ids[index] = active[index].Id;
            keys.AddRange(active[index].Keys);
            offsets[index + 1] = keys.Count;
        }

        int[] keyArray = keys.ToArray();
        int[] uniqueKeys = keyArray.Distinct().ToArray();
        int[] initiallyDown = uniqueKeys.Where(isKeyDown).ToArray();

        lock (_sync)
        {
            int status = SetBindingsNative(
                _handle,
                ids,
                ids.Length,
                offsets,
                offsets.Length,
                keyArray,
                keyArray.Length,
                initiallyDown,
                initiallyDown.Length);
            ThrowOnFailure(status, "set bindings");
            _keys = uniqueKeys;
        }
    }

    public int? Tick(Func<int, bool> isKeyDown)
    {
        lock (_sync)
        {
            int[] down = _keys.Where(isKeyDown).ToArray();
            int status = TickNative(_handle, down, down.Length, out int firedId, out int fired);
            ThrowOnFailure(status, "tick");
            return fired == 0 ? null : firedId;
        }
    }

    public void Dispose()
    {
        lock (_sync)
            _handle.Dispose();
    }

    private static void ThrowOnFailure(int status, string operation)
    {
        if (status != 0)
            throw new InvalidOperationException($"Rust hotkey poller failed to {operation} (status {status}).");
    }

    [DllImport("hotkey_poller_rs", EntryPoint = "segra_hotkey_poller_set_bindings", CallingConvention = CallingConvention.Cdecl)]
    private static extern int SetBindingsNative(
        HotkeyPollerHandle handle,
        [In, MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 2)] int[] ids,
        int bindingCount,
        [In, MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 4)] int[] offsets,
        int offsetsCount,
        [In, MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 6)] int[] keys,
        int keyCount,
        [In, MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 8)] int[] initiallyDown,
        int initiallyDownCount);

    [DllImport("hotkey_poller_rs", EntryPoint = "segra_hotkey_poller_tick", CallingConvention = CallingConvention.Cdecl)]
    private static extern int TickNative(
        HotkeyPollerHandle handle,
        [In, MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 2)] int[] downKeys,
        int downCount,
        out int firedId,
        out int fired);

    [DllImport("hotkey_poller_rs", EntryPoint = "segra_hotkey_poller_new", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr CreateNative();

    [DllImport("hotkey_poller_rs", EntryPoint = "segra_hotkey_poller_free", CallingConvention = CallingConvention.Cdecl)]
    private static extern void FreeNative(IntPtr handle);

    private sealed class HotkeyPollerHandle : SafeHandleZeroOrMinusOneIsInvalid
    {
        private HotkeyPollerHandle() : base(ownsHandle: true) { }

        public static HotkeyPollerHandle Create()
        {
            IntPtr native = CreateNative();
            if (native == IntPtr.Zero)
                throw new InvalidOperationException("Rust hotkey poller could not allocate its native state.");

            var result = new HotkeyPollerHandle();
            result.SetHandle(native);
            return result;
        }

        protected override bool ReleaseHandle()
        {
            FreeNative(handle);
            return true;
        }
    }
}
