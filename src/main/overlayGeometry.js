'use strict';

// Pure geometry for the lyrics bar, kept free of Electron so it can be unit tested.

const MIN_OVERLAY_WIDTH = 360;

function clampOverlayWidth(width, areaWidth) {
  return Math.round(Math.max(MIN_OVERLAY_WIDTH, Math.min(width, areaWidth)));
}

/**
 * New { x, width } for the lyrics bar while the user pulls one of its side handles.
 * @param {{ x: number, width: number }} bounds current window bounds
 * @param {'left' | 'right'} edge which side is being pulled
 * @param {number} edgeX screen x the pulled side should move to
 * @param {{ keepCentered: boolean, areaWidth: number }} options keepCentered: preset positions (top / center /
 *   bottom) stay centred so both sides move together; a custom-dragged bar only moves the pulled side.
 */
function resizeFromEdge(bounds, edge, edgeX, { keepCentered, areaWidth }) {
  if (keepCentered) {
    const center = bounds.x + bounds.width / 2;
    const width = clampOverlayWidth(2 * Math.abs(edgeX - center), areaWidth);
    return { x: Math.round(center - width / 2), width };
  }
  const right = bounds.x + bounds.width;
  if (edge === 'left') {
    const width = clampOverlayWidth(right - edgeX, areaWidth);
    return { x: right - width, width };
  }
  return { x: bounds.x, width: clampOverlayWidth(edgeX - bounds.x, areaWidth) };
}

module.exports = {
  MIN_OVERLAY_WIDTH,
  clampOverlayWidth,
  resizeFromEdge
};
