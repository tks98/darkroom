using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;

namespace Darkroom;

internal static class Announcements
{
    // Announce transitions, never the elapsed clock or a stream of slider previews.
    internal static void Speak(TextBlock status)
    {
        if (!status.IsLoaded || !AutomationPeer.ListenerExists(AutomationEvents.LiveRegionChanged)) return;
        AutomationProperties.SetLiveSetting(status, AutomationLiveSetting.Polite);
        FrameworkElementAutomationPeer.CreatePeerForElement(status)?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
    }
}
