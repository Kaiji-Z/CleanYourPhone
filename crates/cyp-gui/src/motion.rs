//! 动效。
//!
//! 动效只做三件事：**确认你点了、说清状态变了、换页时保持连续**。悬停不位移，
//! 列表不做逐条飞入，没有装饰性的循环。缓动一律是减速曲线，唯一的例外是对勾的「弹一下」。
//!
//! 这版 iced 没有现成的动画控件，也没有每帧订阅，所以分成两半：
//! - 动画状态存在视图里（[`Tween`] / [`Pulse`]），`view` 按传入的时刻算出该画什么样；
//! - 外壳在有动画进行时订阅一个 16 ms 的定时器驱动重绘（见 `gui.rs` 的 `subscription`）。
//!
//! 系统关掉「动画效果」时（[`reduced`]），所有动画直接落在终态：只保留颜色变化，不做位移。
//! 要在真窗口里看这条路径，设环境变量 `CYP_REDUCE_MOTION=1`。

use iced::Color;
use iced::animation::{Animation, Easing};
use iced::time::Instant;
use std::sync::LazyLock;
use std::time::Duration;

/// 时长（毫秒，最多 65 秒——界面动效用不到那么长）。时间长短要和距离、后果相称：
/// 立即反馈最短，换页居中，完成页最长。写在 [`Tween`] 的类型参数里，用错了编译器会说
pub mod duration {
    /// 勾选、按下这类立即反馈
    pub const FEEDBACK: u16 = 160;
    /// 勾选框的「弹一下」
    pub const POP: u16 = 180;
    /// 弹窗进场
    pub const OVERLAY: u16 = 180;
    /// 换页：新页面从下方落位
    pub const ENTER: u16 = 220;
    /// 侧栏里当前步骤的高亮块滑到新位置
    pub const SLIDE: u16 = 240;
    /// 进度百分比追上后台报的数
    pub const TWEEN: u16 = 400;
    /// 完成页的对勾入场（全界面唯一精心设计的一刻）
    pub const HERO: u16 = 640;
    /// 读应用名称时占位条的呼吸（半个周期）
    pub const BREATH: u16 = 1100;
    /// 擦痕的亮点来回滑动（单程）
    pub const SWEEP: u16 = 1400;
}

/// 减速曲线：`cubic-bezier(0.16, 1, 0.3, 1)` 这一族，落位干脆
pub const EASE_OUT: Easing = Easing::EaseOutQuint;
/// 略微过冲再落回，只给对勾的入场用
const POP_CURVE: Easing = Easing::EaseOutBack;

#[cfg(test)]
thread_local! {
    static MOCK_NOW: std::cell::RefCell<Option<Instant>> = const { std::cell::RefCell::new(None) };
}

/// 现在的时刻。测试里可以用 [`with_clock`] 换成固定的时刻，让动画可以重复
#[must_use]
pub fn now() -> Instant {
    #[cfg(test)]
    if let Some(mock) = MOCK_NOW.with(|slot| *slot.borrow()) {
        return mock;
    }

    Instant::now()
}

/// 测试里把「现在」固定成 `at`，只在 `run` 里生效
#[cfg(test)]
pub fn with_clock<R>(at: Instant, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<Instant>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MOCK_NOW.with(|slot| *slot.borrow_mut() = self.0);
        }
    }
    let previous = MOCK_NOW.with(|slot| slot.replace(Some(at)));
    let _restore = Restore(previous);
    run()
}

#[cfg(test)]
thread_local! {
    static REDUCED_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// 系统是不是关掉了动画效果。关掉后动效直接落在终态：不做位移，只保留颜色变化。
/// 启动时读一次
#[must_use]
pub fn reduced() -> bool {
    #[cfg(test)]
    if let Some(forced) = REDUCED_OVERRIDE.get() {
        return forced;
    }

    *REDUCED
}

/// 测试里强制「减少动效」开关，只在 `run` 里生效
#[cfg(test)]
pub fn with_reduced<R>(reduced: bool, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            REDUCED_OVERRIDE.with(|slot| slot.set(self.0));
        }
    }
    let previous = REDUCED_OVERRIDE.with(|slot| slot.replace(Some(reduced)));
    let _restore = Restore(previous);
    run()
}

static REDUCED: LazyLock<bool> = LazyLock::new(|| {
    #[cfg(not(test))]
    {
        std::env::var_os("CYP_REDUCE_MOTION").is_some_and(|value| value != "0")
            || system_reduces_motion()
    }
    #[cfg(test)]
    {
        // 测试不读系统设置：断言的是动效本身，结果不该跟着开发机变（Windows 上关掉「动画效果」、
        // 或者在没有桌面的会话里跑测试，系统都会说「关了」）。要测「减少动效」用 `with_reduced`
        false
    }
});

/// Windows：设置 → 辅助功能 → 视觉效果 → 「动画效果」。
/// `SPI_GETCLIENTAREAANIMATION` 就是系统自己给原生控件做不做过渡用的那个开关
#[cfg(all(windows, not(test)))]
fn system_reduces_motion() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(
            ui_action: u32,
            ui_param: u32,
            pv_param: *mut core::ffi::c_void,
            f_win_ini: u32,
        ) -> i32;
    }

    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;

    let mut enabled: i32 = 0;
    // SAFETY: 只往一个有效的 i32 位置里写，这个调用不接管指针
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::addr_of_mut!(enabled).cast(),
            0,
        )
    };
    // 读不到的时候按「没有关」处理
    ok != 0 && enabled == 0
}

/// 其它系统暂时没有对应的开关：动效全开
#[cfg(all(not(windows), not(test)))]
fn system_reduces_motion() -> bool {
    false
}

/// 一个数的补间：从当前值平滑地走到目标值。中途改目标，会从当前值接着走，
/// 不会跳回起点。时长写在类型里（[`Tween::<240>`] 是 240 ms），用错了编译器会说
#[derive(Debug, Clone)]
pub struct Tween<const MS: u16> {
    anim: Animation<f32>,
}

impl<const MS: u16> Tween<MS> {
    /// 停在 `value` 的补间
    #[must_use]
    pub fn settled(value: f32) -> Self {
        Self {
            anim: Animation::new(value)
                .duration(Duration::from_millis(u64::from(MS)))
                .easing(EASE_OUT),
        }
    }

    /// 开始走向 `to`
    pub fn go(&mut self, to: f32, now: Instant) {
        self.anim.go_mut(to, now);
    }

    /// 现在该画的值。系统关了动效时直接是目标值
    #[must_use]
    pub fn at(&self, now: Instant) -> f32 {
        if reduced() {
            return self.target();
        }
        self.anim.interpolate_with(|value| value, now)
    }

    /// 目标值
    #[must_use]
    pub fn target(&self) -> f32 {
        self.anim.value()
    }

    /// 还在走
    #[must_use]
    pub fn is_running(&self, now: Instant) -> bool {
        !reduced() && self.anim.is_animating(now)
    }
}

impl<const MS: u16> Default for Tween<MS> {
    fn default() -> Self {
        Self::settled(0.0)
    }
}

/// 一次性脉冲：[`fire`](Pulse::fire) 之后从 0 走到 1，走完停在 1；再 `fire` 从头走。
/// 没放过的时候就是 1（终态），所以还没开始动之前看到的都是落定的样子
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pulse {
    fired: Option<Instant>,
}

impl Pulse {
    /// 从现在开始走一遍
    pub fn fire(&mut self, now: Instant) {
        self.fired = Some(now);
    }

    /// 0..1 的进度。`delay` 是开始前先等多久（用来排先后顺序），走完用 `ms`。
    /// 没放过、或者系统关了动效时都是 1
    #[must_use]
    pub fn at(&self, now: Instant, delay: u16, ms: u16) -> f32 {
        let Some(fired) = self.fired else {
            return 1.0;
        };
        if reduced() {
            return 1.0;
        }
        let elapsed =
            now.saturating_duration_since(fired).as_secs_f32() * 1000.0 - f32::from(delay);
        (elapsed / f32::from(ms)).clamp(0.0, 1.0)
    }

    /// 正在走
    #[must_use]
    pub fn is_running(&self, now: Instant, delay: u16, ms: u16) -> bool {
        let progress = self.at(now, delay, ms);
        progress > 0.0 && progress < 1.0
    }
}

/// 「弹一下」的形状：0 → 1 → 0。乘在尺寸上就是「变大再恢复」
#[must_use]
pub fn bump(progress: f32) -> f32 {
    f32::sin(std::f32::consts::PI * progress)
}

/// 把一个线性进度（[`Pulse::at`] 给的就是线性的）换成减速曲线：淡入、落位用
#[must_use]
pub fn ease_out(progress: f32) -> f32 {
    EASE_OUT.value(progress)
}

/// 入场的「弹一下」：从 0 弹到略微过冲，再落回 1。乘在尺寸上
#[must_use]
pub fn pop(progress: f32) -> f32 {
    POP_CURVE.value(progress)
}

/// 来回循环的进度（0 → 1 → 0），走完一个来回用 `ms`。只给「正在忙」的界面用：
/// 占位条的呼吸、擦痕的亮点。从 [`start`](Cycle::start) 的那一刻起算，所以每次都从起点出发
/// （呼吸从最暗开始亮、亮点从左边开始滑），不会一上来就闪一下。
/// 没在走、或者系统关了动效时恒为 0
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cycle {
    started: Option<Instant>,
}

impl Cycle {
    /// 开始循环。已经在走的话不打断（相位不跳）
    pub fn start(&mut self, now: Instant) {
        if self.started.is_none() {
            self.started = Some(now);
        }
    }

    /// 停止
    pub fn stop(&mut self) {
        self.started = None;
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.started.is_some()
    }

    /// 0..1 的进度
    #[must_use]
    pub fn at(&self, now: Instant, ms: u16) -> f32 {
        let Some(started) = self.started else {
            return 0.0;
        };
        if reduced() {
            return 0.0;
        }
        let elapsed = now.saturating_duration_since(started).as_secs_f32() * 1000.0;
        0.5 - 0.5 * f32::cos(2.0 * std::f32::consts::PI * elapsed / f32::from(ms))
    }
}

/// 两个数之间取中间值
#[must_use]
pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// 两个颜色之间取中间值（行底色的渐变）
#[must_use]
pub fn mix(from: Color, to: Color, t: f32) -> Color {
    Color {
        r: lerp(from.r, to.r, t),
        g: lerp(from.g, to.g, t),
        b: lerp(from.b, to.b, t),
        a: lerp(from.a, to.a, t),
    }
}

#[cfg(test)]
// 断言的是精确的起点 / 终点值（0、0.5、1），不是「差不多」
#[allow(clippy::float_cmp, reason = "见上")]
mod tests {
    use super::*;

    fn t0() -> Instant {
        // 一个固定的起点：`Instant` 没有常量构造，取第一次用到时的时刻
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        *START
    }

    fn at(ms: u64) -> Instant {
        t0() + Duration::from_millis(ms)
    }

    #[test]
    fn tween_eases_from_where_it_is_to_the_target() {
        let mut tween = Tween::<200>::settled(0.0);
        assert_eq!(tween.at(at(0)), 0.0);
        assert!(!tween.is_running(at(0)));

        tween.go(1.0, at(0));
        assert_eq!(tween.target(), 1.0);
        assert!((tween.at(at(0))).abs() < f32::EPSILON);
        let early = tween.at(at(40));
        let middle = tween.at(at(100));
        assert!(
            early > 0.0 && early < middle,
            "{early} 应该在 0 和 {middle} 之间"
        );
        // 减速曲线：前一半走完的路比后一半多
        assert!(middle > 0.5, "减速曲线前一半应该走过半：{middle}");
        assert!((tween.at(at(200)) - 1.0).abs() < 1e-4);
        assert!((tween.at(at(999)) - 1.0).abs() < 1e-4);
        assert!(!tween.is_running(at(200)));
        assert!(tween.is_running(at(100)));
    }

    /// 中途改目标：从当前值接着走，不跳回起点
    #[test]
    fn interrupted_tween_continues_from_the_current_value() {
        let mut tween = Tween::<200>::settled(0.0);
        tween.go(1.0, at(0));
        let halfway = tween.at(at(100));
        tween.go(0.0, at(100));
        let just_after = tween.at(at(101));
        assert!(
            (just_after - halfway).abs() < 0.05,
            "改目标之后的下一刻应该还在 {halfway} 附近，实际 {just_after}"
        );
        assert!((tween.at(at(300)) - 0.0).abs() < 1e-4);
    }

    #[test]
    fn going_to_the_same_target_does_not_replay() {
        let mut tween = Tween::<200>::settled(1.0);
        tween.go(1.0, at(0));
        assert!(!tween.is_running(at(1)));
    }

    #[test]
    fn pulse_walks_once_and_replays_on_refire() {
        let mut pulse = Pulse::default();
        assert_eq!(pulse.at(at(0), 0, 180), 1.0, "没放过时就是终态");

        pulse.fire(at(0));
        assert_eq!(pulse.at(at(0), 0, 180), 0.0);
        assert_eq!(pulse.at(at(90), 0, 180), 0.5);
        assert_eq!(pulse.at(at(180), 0, 180), 1.0);
        assert!(pulse.is_running(at(90), 0, 180));
        assert!(!pulse.is_running(at(500), 0, 180));

        pulse.fire(at(500));
        assert_eq!(pulse.at(at(500), 0, 180), 0.0, "再放一次要从头来");
    }

    #[test]
    fn pulse_delay_holds_at_zero_until_it_starts() {
        let mut pulse = Pulse::default();
        pulse.fire(at(0));
        assert_eq!(pulse.at(at(100), 200, 300), 0.0);
        assert!((pulse.at(at(350), 200, 300) - 0.5).abs() < 1e-4);
        assert_eq!(pulse.at(at(900), 200, 300), 1.0);
    }

    #[test]
    fn bump_rises_and_falls_and_pop_settles_at_one() {
        assert!((bump(0.0)).abs() < 1e-6);
        assert!((bump(0.5) - 1.0).abs() < 1e-6);
        assert!(bump(1.0).abs() < 1e-4);
        assert!(pop(1.0) - 1.0 < 1e-4, "入场最后落回 1：{}", pop(1.0));
        assert!(pop(0.6) > 1.0, "入场中途略微过冲：{}", pop(0.6));
    }

    #[test]
    fn cycle_goes_back_and_forth_with_the_given_period() {
        let mut cycle = Cycle::default();
        assert_eq!(cycle.at(at(500), 1000), 0.0, "没开始时不画");
        assert!(!cycle.is_running());

        cycle.start(at(100));
        assert!(cycle.is_running());
        cycle.start(at(400));
        assert_eq!(cycle.at(at(100), 1000), 0.0, "已经在走时不重头开始");
        for step in 100..2100 {
            let value = cycle.at(at(step), 1000);
            assert!((0.0..=1.0).contains(&value), "{step} ms: {value}");
        }
        assert!(
            (cycle.at(at(600), 1000) - 1.0).abs() < 1e-3,
            "半个周期到对面"
        );
        assert!((cycle.at(at(1100), 1000)).abs() < 1e-3, "一个周期回到起点");

        cycle.stop();
        assert_eq!(cycle.at(at(700), 1000), 0.0);
        assert!(!cycle.is_running());
    }

    #[test]
    fn mix_blends_every_channel() {
        let a = Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        let b = Color {
            r: 1.0,
            g: 0.4,
            b: 0.2,
            a: 0.5,
        };
        let half = mix(a, b, 0.5);
        assert_eq!(half.r, 0.5);
        assert!((half.a - 0.75).abs() < 1e-6);
        assert_eq!(mix(a, b, 1.0), b);
    }

    /// 减少动效：位移全部落定，循环停在起点，但状态本身（目标值）不变
    #[test]
    fn reduced_motion_lands_on_the_end_state() {
        let before = reduced();
        with_reduced(true, || {
            let mut tween = Tween::<200>::settled(0.0);
            tween.go(1.0, at(0));
            assert_eq!(tween.at(at(0)), 1.0);
            assert!(!tween.is_running(at(1)));

            let mut pulse = Pulse::default();
            pulse.fire(at(0));
            assert_eq!(pulse.at(at(0), 200, 300), 1.0);
            assert!(!pulse.is_running(at(5), 200, 300));

            let mut cycle = Cycle::default();
            cycle.start(at(0));
            assert!(
                cycle.is_running(),
                "关了动效循环照样「在走」，只是画出来停在起点"
            );
            assert_eq!(cycle.at(at(500), 1000), 0.0);
        });
        assert_eq!(
            reduced(),
            before,
            "出了作用域要恢复成原来的设置（这台机器上关没关动效由系统决定）"
        );
    }

    #[test]
    fn clock_override_applies_only_inside_its_scope() {
        let real = now();
        with_clock(at(5000), || {
            assert_eq!(now(), at(5000));
            with_clock(at(9000), || assert_eq!(now(), at(9000)));
            assert_eq!(now(), at(5000), "嵌套的时钟退出后要恢复外面那一层");
        });
        assert!(now() >= real);
    }
}
