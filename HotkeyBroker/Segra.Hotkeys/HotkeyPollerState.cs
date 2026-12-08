using System.Globalization;

namespace Segra.Hotkeys;

/// <summary>
/// Platform-independent state for the hotkey broker. Physical key polling stays in the broker;
/// this type owns binding replacement, rising-edge detection, and overlap priority.
/// </summary>
internal sealed class HotkeyPollerStateMachine
{
    private sealed class Binding
    {
        public required int Id { get; init; }
        public required int[] Keys { get; init; }
        public bool WasDown { get; set; }
    }

    private readonly object _lock = new();
    private Binding[] _bindings = [];

    public void SetBindings(IReadOnlyList<(int Id, int[] Keys)> bindings, Func<int, bool> isKeyDown)
    {
        var next = bindings
            .Where(binding => binding.Keys.Length > 0)
            .Select(binding => new Binding
            {
                Id = binding.Id,
                Keys = binding.Keys,
                // A binding applied while held is already down; it must first be released.
                WasDown = AreAllDown(binding.Keys, isKeyDown),
            })
            .ToArray();

        lock (_lock)
            _bindings = next;
    }

    public int? Tick(Func<int, bool> isKeyDown)
    {
        Binding[] bindings;
        lock (_lock)
            bindings = _bindings;

        if (bindings.Length == 0)
            return null;

        Binding? fired = null;
        foreach (var binding in bindings)
        {
            bool down = AreAllDown(binding.Keys, isKeyDown);
            if (down && !binding.WasDown && (fired is null || binding.Keys.Length > fired.Keys.Length))
                fired = binding;

            binding.WasDown = down;
        }

        return fired?.Id;
    }

    private static bool AreAllDown(int[] keys, Func<int, bool> isKeyDown)
    {
        foreach (int key in keys)
        {
            if (!isKeyDown(key))
                return false;
        }
        return true;
    }
}

/// <summary>
/// Deterministic Rust Anything reference entry point for the broker's real state machine.
/// Input grammar: bindings#keys-held-when-applied#frame#frame...; bindings are id:key+key,
/// and each frame is a comma-separated set of currently held virtual-key codes.
/// </summary>
public static class HotkeyPollerStateReference
{
    public static string Replay(string trace)
    {
        string[] fields = (trace ?? string.Empty).Split('#');
        if (fields.Length < 2 || !TryParseBindings(fields[0], out var bindings) ||
            !TryParseKeys(fields[1], out var heldKeys))
            return string.Empty;

        var state = new HotkeyPollerStateMachine();
        var down = new HashSet<int>(heldKeys);
        state.SetBindings(bindings, key => down.Contains(key));

        var fired = new List<int>();
        for (int i = 2; i < fields.Length; i++)
        {
            if (!TryParseKeys(fields[i], out var frame))
                return string.Empty;

            down = new HashSet<int>(frame);
            if (state.Tick(key => down.Contains(key)) is int id)
                fired.Add(id);
        }

        return string.Join(',', fired);
    }

    private static bool TryParseBindings(string input, out List<(int Id, int[] Keys)> bindings)
    {
        bindings = [];
        if (input.Length == 0)
            return true;

        foreach (string item in input.Split(','))
        {
            int colon = item.IndexOf(':');
            if (colon <= 0 || !int.TryParse(item.AsSpan(0, colon), NumberStyles.Integer, CultureInfo.InvariantCulture, out int id))
                return false;

            if (!TryParseKeys(item[(colon + 1)..].Replace('+', ','), out int[] keys))
                return false;

            bindings.Add((id, keys));
        }

        return true;
    }

    private static bool TryParseKeys(string input, out int[] keys)
    {
        if (input.Length == 0)
        {
            keys = [];
            return true;
        }

        var parsed = new List<int>();
        foreach (string item in input.Split(','))
        {
            if (!int.TryParse(item, NumberStyles.Integer, CultureInfo.InvariantCulture, out int key))
            {
                keys = [];
                return false;
            }

            parsed.Add(key);
        }

        keys = parsed.ToArray();
        return true;
    }
}
