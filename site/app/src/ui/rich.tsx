// The UI SDK's tooltip and slider, fetched once there's a song (common.tsx shows plain ones till then).
import type { ComponentProps, ReactNode } from "react";
import { Slider, SliderControl, SliderIndicator, SliderThumb, SliderTrack } from "@ui-sdk/react/slider";
import { Tooltip, TooltipContent, TooltipTrigger } from "@ui-sdk/react/tooltip";
import type { RangeProps } from "./common";

export function TipButton({ label, children, ...rest }: ComponentProps<"button"> & { label: string; children: ReactNode }) {
  return (
    <Tooltip>
      <TooltipTrigger render={<button type="button" aria-label={label} {...rest} />}>{children}</TooltipTrigger>
      <TooltipContent className="tip">{label}</TooltipContent>
    </Tooltip>
  );
}

export function SdkRange(props: RangeProps) {
  return (
    <Slider
      className={`range ${props.className ?? ""}`}
      value={props.value}
      min={props.min ?? 0}
      max={props.max}
      step={props.step}
      disabled={props.disabled}
      format={props.format}
      onValueChange={(v) => props.onChange(v as number)}
      onValueCommit={(v) => props.onCommit?.(v as number)}
    >
      <SliderControl className="range-control">
        <SliderTrack className="range-track">
          <SliderIndicator className="range-fill" />
          <SliderThumb className="range-thumb" aria-label={props.label} />
        </SliderTrack>
      </SliderControl>
    </Slider>
  );
}
