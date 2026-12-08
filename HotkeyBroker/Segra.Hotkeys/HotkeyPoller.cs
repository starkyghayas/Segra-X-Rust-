namespace Segra.Hotkeys;

/// <summary>
/// Polls global key state in the UIAccess broker and delegates rising-edge matching to Rust.
/// Unrelated held keys never block a match; the most specific overlapping binding wins.
/// </summary>
internal sealed class HotkeyPoller : IDisposable
{
    private readonly Action<int> _onFired;
    private readonly Func<int, bool> _isKeyDown;
    private readonly HotkeyPollerNative _state = new();

    public HotkeyPoller(Action<int> onFired) : this(onFired, NativeMethods.IsKeyDown) { }

    internal HotkeyPoller(Action<int> onFired, Func<int, bool> isKeyDown)
    {
        _onFired = onFired;
        _isKeyDown = isKeyDown;
    }

    public void SetBindings(IReadOnlyList<KeyBinding> bindings) => _state.SetBindings(bindings, _isKeyDown);

    public void Tick()
    {
        if (_state.Tick(_isKeyDown) is int id)
            _onFired(id);
    }

    public void Dispose() => _state.Dispose();
}
