import 'dart:async';
import 'package:material_ui/material_ui.dart';

import '../../core/controller/cosmic_controller.dart';
import '../../widgets/frosted_chrome.dart';
import '../profiler/profiler_page.dart';
import '../system/system_page.dart';
import '../touch/touch_page.dart';

class HomeShell extends StatefulWidget {
  const HomeShell({
    super.key,
    required this.controller,
    this.enableTelemetryPolling = true,
  });

  final CosmicController controller;
  final bool enableTelemetryPolling;

  @override
  State<HomeShell> createState() => _HomeShellState();
}

class _HomeShellState extends State<HomeShell> with WidgetsBindingObserver {
  int _selectedIndex = 1;
  Timer? _telemetryTimer;

  void _syncPolling() {
    if (!widget.enableTelemetryPolling || !_isResumed || _selectedIndex != 1) {
      _stopPolling();
      return;
    }
    if (_telemetryTimer != null) return;
    _telemetryTimer = Timer.periodic(const Duration(seconds: 2), (_) {
      widget.controller.refreshTelemetry();
    });
  }

  void _stopPolling() {
    _telemetryTimer?.cancel();
    _telemetryTimer = null;
  }

  bool _isResumed = true;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    widget.controller.syncFromColorOs();
    _syncPolling();
  }

  @override
  void dispose() {
    _stopPolling();
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) {
      _isResumed = true;
      widget.controller.syncFromColorOs();
      widget.controller.refreshTelemetry();
      _syncPolling();
    } else if (state == AppLifecycleState.inactive ||
        state == AppLifecycleState.hidden ||
        state == AppLifecycleState.paused) {
      _isResumed = false;
      _stopPolling();
    }
  }

  Widget _buildPage(int index) {
    return switch (index) {
      0 => TouchPage(
        key: const ValueKey('touch_tab'),
        controller: widget.controller,
      ),
      1 => ProfilerPage(
        key: const ValueKey('thermal_tab'),
        controller: widget.controller,
      ),
      _ => SystemPage(
        key: const ValueKey('system_tab'),
        controller: widget.controller,
      ),
    };
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        return Scaffold(
          extendBody: true,
          body: Stack(
            children: [
              const Positioned.fill(child: _SoftGlow()),
              AnimatedSwitcher(
                duration: const Duration(milliseconds: 420),
                switchInCurve: Curves.easeOutQuart,
                switchOutCurve: Curves.easeInQuart,
                transitionBuilder: (child, animation) => FadeTransition(
                  opacity: animation,
                  child: SlideTransition(
                    position: Tween<Offset>(
                      begin: const Offset(0, 0.035),
                      end: Offset.zero,
                    ).animate(animation),
                    child: ScaleTransition(
                      scale: Tween<double>(
                        begin: 0.98,
                        end: 1,
                      ).animate(animation),
                      child: child,
                    ),
                  ),
                ),
                child: _buildPage(_selectedIndex),
              ),
            ],
          ),
          bottomNavigationBar: CosmicFloatingNavBar(
            selectedIndex: _selectedIndex,
            onSelected: (idx) {
              setState(() => _selectedIndex = idx);
              if (idx == 1) {
                widget.controller.refreshTelemetry();
              }
              _syncPolling();
            },
            items: const [
              CosmicNavItem(
                label: 'Touch',
                icon: Icons.touch_app_outlined,
                selectedIcon: Icons.touch_app_rounded,
              ),
              CosmicNavItem(
                label: 'Thermal',
                icon: Icons.local_fire_department_outlined,
                selectedIcon: Icons.local_fire_department_rounded,
              ),
              CosmicNavItem(
                label: 'System',
                icon: Icons.tune_outlined,
                selectedIcon: Icons.tune_rounded,
              ),
            ],
          ),
        );
      },
    );
  }
}

/// Blurred-looking colour blobs. Plain radial gradients, so they cost no
/// runtime blur, and they give the translucent cards something to show.
class _SoftGlow extends StatelessWidget {
  const _SoftGlow();

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    Widget blob(Alignment center, Color color) => Positioned.fill(
      child: DecoratedBox(
        decoration: BoxDecoration(
          gradient: RadialGradient(
            center: center,
            radius: 0.9,
            colors: [color.withValues(alpha: 0.22), color.withValues(alpha: 0)],
          ),
        ),
      ),
    );
    return RepaintBoundary(
      child: Stack(
        children: [
          blob(const Alignment(-1.1, -0.7), scheme.primary),
          blob(const Alignment(1.2, 0.1), scheme.tertiary),
          blob(const Alignment(-0.6, 1.0), scheme.secondary),
        ],
      ),
    );
  }
}
