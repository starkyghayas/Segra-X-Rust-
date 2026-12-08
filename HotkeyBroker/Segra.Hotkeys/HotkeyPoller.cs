namespace Segra.Hotkeys;

/// <summary>
/// Polls the global key state and reports the id of a binding once per press (rising edge).
///
/// Unrelated held keys never block a match, but when two bindings overlap (e.g. F8 and Ctrl+F8)
/// only the most specific one fires for a given press: within a single tick the binding with the
/// most keys wins.
/// </summary>
internal sealed class HotkeyPoller
{
    private readonly Action<int> _onFired;
    private readonly HotkeyPollerStateMachine _state = new();

    public HotkeyPoller(Action<int> onFired) => _onFired = onFired;

    public void SetBindings(IReadOnlyList<KeyBinding> bindings)
    {
        var next = bindings.Select(b => (b.Id, b.Keys)).ToArray();
        _state.SetBindings(next, NativeMethods.IsKeyDown);
    }

    public void Tick()
    {
        int? fired = _state.Tick(NativeMethods.IsKeyDown);
        if (fired is int id)
            _onFired(id);
    }
}
