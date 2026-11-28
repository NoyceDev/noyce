import { redirect } from "next/navigation";

// Settings live inside the app now; old links open it there.
export default function Page() {
  redirect("/console#settings");
}
