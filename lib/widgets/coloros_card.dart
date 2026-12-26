import 'package:material_ui/material_ui.dart';

import '../theme/cosmic_theme.dart';

/// ColorOS-style section label sitting above a grouped card.
class CosmicSectionHeader extends StatelessWidget {
  const CosmicSectionHeader({
    super.key,
    required this.title,
    this.trailing,
    this.topPadding = 14,
    this.bottomPadding = 6,
  });

  final String title;
  final Widget? trailing;
  final double topPadding;
  final double bottomPadding;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: EdgeInsets.fromLTRB(8, topPadding, 8, bottomPadding),
      child: Row(
        children: [
          Text(
            title.toUpperCase(),
            style: theme.textTheme.labelMedium?.copyWith(
              fontSize: 11.5,
              fontWeight: FontWeight.w700,
              letterSpacing: 0.85,
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
          const Spacer(),
          ?trailing,
        ],
      ),
    );
  }
}

/// ColorOS 15-inspired grouped card container with hairline tonal border
/// and automatic inset dividers between rows.
class ColorOsCardGroup extends StatelessWidget {
  const ColorOsCardGroup({
    super.key,
    required this.children,
    this.dividerIndent = 64,
    this.padding = EdgeInsets.zero,
  });

  final List<Widget> children;
  final double dividerIndent;
  final EdgeInsetsGeometry padding;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;

    final card = Container(
      decoration: BoxDecoration(
        color: theme.colorScheme.surfaceContainerLow.withValues(
          alpha: isDark ? 0.70 : 0.72,
        ),
        borderRadius: BorderRadius.circular(CosmicTheme.cardRadius),
        border: Border.all(
          color: theme.colorScheme.outlineVariant.withValues(
            alpha: isDark ? 0.32 : 0.45,
          ),
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: padding,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (var i = 0; i < children.length; i++) ...[
              children[i],
              if (i < children.length - 1)
                Divider(height: 1, indent: dividerIndent, endIndent: 16),
            ],
          ],
        ),
      ),
    );
    return _Entrance(child: card);
  }
}

/// Fades and slides a card up once. Kept alive so scrolling does not replay it.
class _Entrance extends StatefulWidget {
  const _Entrance({required this.child});

  final Widget child;

  @override
  State<_Entrance> createState() => _EntranceState();
}

class _EntranceState extends State<_Entrance>
    with AutomaticKeepAliveClientMixin {
  @override
  bool get wantKeepAlive => true;

  @override
  Widget build(BuildContext context) {
    super.build(context);
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: 0, end: 1),
      duration: const Duration(milliseconds: 450),
      curve: Curves.easeOutCubic,
      child: widget.child,
      builder: (context, t, child) => Opacity(
        opacity: t,
        child: Transform.translate(
          offset: Offset(0, 18 * (1 - t)),
          child: child,
        ),
      ),
    );
  }
}

/// Subtle bottom attribution footer displayed at the end of scrollable pages.
class CosmicFooter extends StatelessWidget {
  const CosmicFooter({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(top: 24, bottom: 8),
      child: Center(
        child: Text(
          'made by hoshikv · port by KacperPorts · MIT License',
          textAlign: TextAlign.center,
          style: theme.textTheme.labelSmall?.copyWith(
            fontSize: 12,
            letterSpacing: 0.2,
            color: theme.colorScheme.onSurfaceVariant.withValues(alpha: 0.65),
          ),
        ),
      ),
    );
  }
}
