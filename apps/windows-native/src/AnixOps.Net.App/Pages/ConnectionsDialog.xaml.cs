using System.Collections.ObjectModel;
using System.ComponentModel;
using AnixOps.Net.App.Controls;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// One connection's row in the open dialog. It stays the same object while the connection stays in its
/// place, so that the keyboard focus stays on its button while the numbers change.
/// </summary>
public sealed class ConnectionLine : INotifyPropertyChanged
{
    private readonly Strings strings;
    private ConnectionRow row;
    private DecisionView decision;
    private bool open;

    public ConnectionLine(ConnectionRow row, Strings strings)
    {
        this.row = row;
        this.strings = strings;
        decision = row.Decision;
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    /// <summary>What the row shows now.</summary>
    public ConnectionRow Row
    {
        get => row;
        set
        {
            if (row == value)
            {
                return;
            }
            row = value;
            // The same lines stay the same list, so that an open view is not drawn again while the counters move.
            if (!decision.Equals(value.Decision))
            {
                decision = value.Decision;
            }
            // Everything the row says comes from the one value.
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(string.Empty));
        }
    }

    public string Title => row.Title;

    public string Details => row.Details;

    /// <summary>Whether the connection can be closed now.</summary>
    public bool CanClose => row.Enabled;

    /// <summary>What the button that shows only a picture does, for the tooltip and a screen reader.</summary>
    public string CloseSays => strings["connections.close"];

    /// <summary>Whether the route decision is shown; closed until the user opens it.</summary>
    public bool IsOpen
    {
        get => open;
        set
        {
            if (open == value)
            {
                return;
            }
            open = value;
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(string.Empty));
        }
    }

    /// <summary>What the button that opens or closes the decision does.</summary>
    public string DetailSays => strings[open ? "connections.trace.hide" : "connections.trace.show"];

    /// <summary>The chevron of that button: down to open, up to close.</summary>
    public string DetailGlyph => open ? "\uE70E" : "\uE70D";

    public string DecisionName => strings["connections.trace.title"];

    public IReadOnlyList<DecisionLine> DecisionLines => decision.Lines;

    /// <summary>The name of the button that opens the menu of this connection.</summary>
    public string MoreSays => strings.Format("extensions.row_more", row.Title);
}

/// <summary>
/// The open connections over the overview page: a search, the count, "close all" and one row per connection
/// with the button that closes it. What the rows say is decided in <see cref="Connections"/>; this draws it
/// and hands what the user asks for to the page.
/// </summary>
public sealed partial class ConnectionsDialog : ContentDialog
{
    private readonly DialogLife life;
    private readonly Strings strings;
    private readonly Action<string> search;
    private readonly Action<ulong> close;
    private readonly Action closeAll;
    private readonly Action<ConnectionRow> goTest;
    private readonly ObservableCollection<ConnectionLine> lines = [];

    /// <param name="search">Called with what the search holds when it changes.</param>
    /// <param name="close">Called with the id of the connection the user closes.</param>
    /// <param name="closeAll">Called when the user closes every connection.</param>
    /// <param name="goTest">Called when the user sends what a connection goes to to a test server.</param>
    public ConnectionsDialog(Strings strings, Action<string> search, Action<ulong> close, Action closeAll, Action<ConnectionRow> goTest)
    {
        this.strings = strings;
        this.search = search;
        this.close = close;
        this.closeAll = closeAll;
        this.goTest = goTest;
        InitializeComponent();
        life = new DialogLife(this);
        Title = strings["overview.connections"];
        CloseButtonText = strings["action.close"];
        DefaultButton = ContentDialogButton.None;
        // A dialog is not under the window's root: it takes the interface language itself (font fallback of ideographs).
        Language = UiLanguage.Tag(strings.Language);
        List.ItemsSource = lines;
        AutomationProperties.SetName(List, strings["overview.connections"]);
        SearchBox.PlaceholderText = strings["connections.search"];
        AutomationProperties.SetName(SearchBox, strings["connections.search"]);
        CloseAllButton.Content = strings["connections.close_all"];
    }

    /// <summary>
    /// Draws what is known now; null while the core has not said. A connection keeps its row for as long as it is
    /// listed, so that what is open and what has the keyboard focus stay.
    /// </summary>
    public void Show(ConnectionsShown? shown)
    {
        if (shown is null)
        {
            // Nothing to search or close yet, and no sentence about it either.
            lines.Clear();
            CountText.Text = "";
            CloseAllButton.IsEnabled = false;
            NoticeText.Visibility = Visibility.Collapsed;
            return;
        }
        Follow(shown.Rows);
        CountText.Text = shown.Count;
        // The search field is always usable: it can be filled before the first connection arrives and changed while it leaves nothing.
        CloseAllButton.IsEnabled = shown.CanCloseAll;
        NoticeText.Text = shown.Notice ?? "";
        NoticeText.Visibility = shown.Notice is null ? Visibility.Collapsed : Visibility.Visible;
    }

    // Rows are matched by id: those that are gone leave, new ones are put in their place, the others stay.
    private void Follow(IReadOnlyList<ConnectionRow> rows)
    {
        var listed = rows.Select(row => row.Id).ToHashSet();
        for (var index = lines.Count - 1; index >= 0; index--)
        {
            if (!listed.Contains(lines[index].Row.Id))
            {
                lines.RemoveAt(index);
            }
        }
        for (var index = 0; index < rows.Count; index++)
        {
            var at = index;
            while (at < lines.Count && lines[at].Row.Id != rows[index].Id)
            {
                at++;
            }
            if (at == lines.Count)
            {
                lines.Insert(index, new ConnectionLine(rows[index], strings));
                continue;
            }
            if (at != index)
            {
                lines.Move(at, index);
            }
            lines[index].Row = rows[index];
        }
    }

    private void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        if (!args.InRecycleQueue && args.Item is ConnectionLine line)
        {
            // Hosts are shown and read as they are written.
            AutomationProperties.SetName(args.ItemContainer, line.Title);
        }
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs e) => search(SearchBox.Text);

    private void OnClose(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is ConnectionLine { CanClose: true } line)
        {
            close(line.Row.Id);
        }
    }

    private void OnDetail(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is ConnectionLine line)
        {
            line.IsOpen = !line.IsOpen;
        }
    }

    private void OnCloseAll(object sender, RoutedEventArgs e) => closeAll();

    private void OnMore(object sender, RoutedEventArgs e)
    {
        if (sender is not FrameworkElement { DataContext: ConnectionLine line } button)
        {
            return;
        }
        var item = new MenuFlyoutItem { Text = strings["environment.go"] };
        AutomationProperties.SetAutomationId(item, "Connections.Redirect");
        var row = line.Row;
        item.Click += (_, _) => goTest(row);
        var menu = new MenuFlyout();
        menu.Items.Add(item);
        UiLanguage.Apply(menu, strings.Language);
        menu.ShowAt(button);
    }

    /// <summary>Closes the dialog if it is open: what it lists belongs to a core that is gone, or a page that is.</summary>
    public void Close() => life.Hide();
}
