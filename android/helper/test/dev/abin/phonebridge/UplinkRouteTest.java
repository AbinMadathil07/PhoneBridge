package dev.abin.phonebridge;

/** Runs with scripts/test-android-helper.sh, on the Mac's own JDK. */
public final class UplinkRouteTest {
    private UplinkRouteTest() {
    }

    public static void main(String[] args) {
        waitsForTheTrackToStart();
        connectsOnlyOnceRouted();
        failsWhenNoRouteAppears();
        checksNowAndThen();
        getsTimeToReconnectAfterLosingTheCall();
        startsOverWithANewTrack();
        System.out.println("UplinkRouteTest: 6 passed");
    }

    private static void waitsForTheTrackToStart() {
        UplinkRoute route = new UplinkRoute();
        check(!route.checkDue(60_000), "a track that isn't playing has no route to check");
        route.started(60_000);
        check(route.checkDue(60_000), "checks once it plays");
        check(route.checked(false, 60_000) == UplinkRoute.State.CONNECTING, "the wait before playing doesn't count");
    }

    private static void connectsOnlyOnceRouted() {
        UplinkRoute route = new UplinkRoute();
        route.started(0);
        check(route.state() == UplinkRoute.State.CONNECTING, "not connected by default");
        check(route.checked(false, 100) == UplinkRoute.State.CONNECTING, "nor without a route");
        check(route.checked(true, 200) == UplinkRoute.State.CONNECTED, "connected once routed");
    }

    private static void failsWhenNoRouteAppears() {
        UplinkRoute route = new UplinkRoute();
        route.started(1_000);
        long limit = 1_000 + UplinkRoute.CONNECT_MS;
        check(route.checked(false, limit - 1) == UplinkRoute.State.CONNECTING, "keeps waiting until the limit");
        check(route.checked(false, limit) == UplinkRoute.State.FAILED, "then gives up on this track");
        check(!route.checkDue(limit + 60_000), "and stops checking it");
    }

    private static void checksNowAndThen() {
        UplinkRoute route = new UplinkRoute();
        route.started(0);
        route.checked(true, 0);
        check(!route.checkDue(UplinkRoute.CHECK_MS - 1), "not on every frame");
        check(route.checkDue(UplinkRoute.CHECK_MS), "but regularly, connected or not");
    }

    private static void getsTimeToReconnectAfterLosingTheCall() {
        UplinkRoute route = new UplinkRoute();
        route.started(0);
        route.checked(true, 100);
        long lost = 60_000;
        check(route.checked(false, lost) == UplinkRoute.State.CONNECTING, "notices the loss at once");
        check(route.checked(false, lost + UplinkRoute.CONNECT_MS - 1) == UplinkRoute.State.CONNECTING, "waits again");
        check(route.checked(false, lost + UplinkRoute.CONNECT_MS) == UplinkRoute.State.FAILED, "then gives up");
    }

    private static void startsOverWithANewTrack() {
        UplinkRoute route = new UplinkRoute();
        route.started(0);
        route.checked(true, 100);
        route.stopped();
        check(route.state() == UplinkRoute.State.CONNECTING, "a released track isn't connected");
        check(!route.checkDue(200), "and isn't checked");
        route.started(90_000);
        check(route.checked(false, 90_100) == UplinkRoute.State.CONNECTING, "a new track gets the full time");
    }

    private static void check(boolean condition, String what) {
        if (!condition) {
            throw new AssertionError(what);
        }
    }
}
