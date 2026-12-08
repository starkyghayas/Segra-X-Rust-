using Segra.Hotkeys;

var fired = new List<int>();
var down = new HashSet<int>();

using (var poller = new HotkeyPoller(fired.Add, down.Contains))
{
    poller.SetBindings([
        new KeyBinding(10, [65]),
        new KeyBinding(20, [65, 17]),
    ]);

    down.UnionWith([65, 17, 90]);
    poller.Tick();
    poller.Tick();
    down.Remove(17);
    poller.Tick();
    down.Clear();
    poller.Tick();
    down.UnionWith([65, 17]);
    poller.Tick();
}

if (!fired.SequenceEqual([20, 20]))
    throw new InvalidOperationException($"Expected most-specific rising edges [20, 20], got [{string.Join(", ", fired)}].");

var initiallyHeld = new HashSet<int> { 70 };
var seededEvents = new List<int>();
using (var poller = new HotkeyPoller(seededEvents.Add, initiallyHeld.Contains))
{
    poller.SetBindings([new KeyBinding(30, [70])]);
    poller.Tick();
    initiallyHeld.Clear();
    poller.Tick();
    initiallyHeld.Add(70);
    poller.Tick();
}

if (!seededEvents.SequenceEqual([30]))
    throw new InvalidOperationException($"Expected a single event after release/repress, got [{string.Join(", ", seededEvents)}].");

Console.WriteLine("Rust-backed hotkey poller smoke passed.");
