// The toasts' region, in its own root: made with the first toast.
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { toast, Toast, ToastClose, ToastDescription, ToastRegion, ToastTitle } from "@ui-sdk/react/toast";
import { X } from "lucide-react";
import { t } from "../strings";

const root = createRoot(document.body.appendChild(document.createElement("div")));
let mounted = false;

export function show(text: string, options?: { duration: number }) {
  if (!mounted) {
    mounted = true;
    flushSync(() =>
      root.render(
        <ToastRegion className="toasts">
          {() => (
            <Toast className="toast">
              <div>
                <ToastTitle />
                <ToastDescription />
              </div>
              <ToastClose className="icon-btn" aria-label={t.close}>
                <X aria-hidden="true" />
              </ToastClose>
            </Toast>
          )}
        </ToastRegion>,
      ),
    );
  }
  toast(text, options);
}
