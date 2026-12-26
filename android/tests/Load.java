public final class Load {
 public static void main(String[] args) throws Exception {
  System.loadLibrary("mcbtodo_desktop");
  Class<?> entry=Class.forName("dev.gpui.mobile.GpuiActivity",false,Load.class.getClassLoader());
  if(!android.app.Activity.class.isAssignableFrom(entry))throw new AssertionError("not a native host");
  entry.getMethod("gpuiStartupError",String.class);
  entry.getDeclaredMethod("nativeStart",String.class,boolean.class);
  Class<?> upgrade=Class.forName("dev.gpui.mobile.UpgradeActivity",false,Load.class.getClassLoader());
  upgrade.getDeclaredMethod("nativePrepare",String.class,String.class);
  entry.getDeclaredMethod("nativeSurface",android.view.Surface.class,float.class);
  System.out.println("PASS GPUI Activity class and actual library load on "+System.getProperty("os.arch"));
 }
}
