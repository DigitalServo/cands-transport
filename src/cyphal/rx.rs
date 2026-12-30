use super::{crc_add, CyphalError, CyphalMiddleware};
use super::defines::*;

impl <const MTU: usize> CyphalMiddleware<MTU> {

    /// Interpret a CAN frame with an extended ID as a Cyphal frame.
    pub fn parse_frame(&self, can_id: u32, data: &[u8]) -> Result<CyphalRxPacket<MTU>, CyphalError> {

        if data.len() > MTU {
            return Err(CyphalError::InvalidFrameLength);
        }
        // Every Cyphal frame has a tail byte.
        let Some((&tail, data)) = data.split_last() else {
            return Err(CyphalError::InvalidFrameLength);
        };

        let xid: u32 = can_id & CAN_EXT_ID_MASK;

        let start_of_transfer: bool = (tail & TAIL_START_OF_TRANSFER) != 0;
        let end_of_transfer: bool = (tail & TAIL_END_OF_TRANSFER) != 0;
        let frame_type: CyphalRxPacketType = match (start_of_transfer, end_of_transfer) {
            (true, true) => CyphalRxPacketType::SignleFrame,
            (true, false) => CyphalRxPacketType::MultiFrameStart,
            (false, true) => CyphalRxPacketType::MultiFrameEnd,
            (false, false) => CyphalRxPacketType::MultiFrameInProcess
        };

        let mut payload: [u8; MTU] = [0; MTU];
        payload[..data.len()].copy_from_slice(data);

        let transfer_kind: CyphalTransferKind = if (xid & FLAG_SERVICE_NOT_MESSAGE) == 0 {
            CyphalTransferKind::Message
        } else if (xid & FLAG_REQUEST_NOT_RESPONSE) != 0 {
            CyphalTransferKind::Request
        } else {
            CyphalTransferKind::Response
        };

        let node_id: CyphalNodeID = (xid & CYPHAL_NODE_ID_MAX as u32) as u8;
        let (port_id, source_node_id, destination_node_id) = match transfer_kind {
            CyphalTransferKind::Message => (
                ((xid >> OFFSET_SUBJECT_ID) & CYPHAL_SUBJECT_ID_MAX as u32) as u16,
                if (xid & FLAG_ANONYMOUS_MESSAGE) != 0 { CYPHAL_NODE_ID_UNSET } else { node_id },
                CYPHAL_NODE_ID_UNSET,
            ),
            _ => (
                ((xid >> OFFSET_SERVICE_ID) & CYPHAL_SERVICE_ID_MAX as u32) as u16,
                node_id,
                ((xid >> OFFSET_DST_NODE_ID) & CYPHAL_NODE_ID_MAX as u32) as u8,
            ),
        };

        Ok(CyphalRxPacket {
            xid,
            payload,
            payload_size: data.len(),
            status: CyphalRxPacketStatus {
                frame_type,
                toggle: (tail & TAIL_TOGGLE) != 0,
            },
            props: CyphalRxProps {
                priority: CyphalPriority::from(((xid >> OFFSET_PRIORITY) & CYPHAL_PRIORITY_MAX as u32) as u8),
                transfer_id: tail & CYPHAL_TRANSFER_ID_MAX,
                transfer_kind,
                port_id,
                source_node_id,
                destination_node_id
            },
        })
    }
}

/// Reconstruct transfers from received frames.
///
/// A CAN ID identifies a session, i.e., a pair of nodes and a port.
/// A node sends frames of a session in order, so that each session has at most one transfer in progress.
#[derive(Debug, Default)]
pub struct CyphalRxAssembler {
    in_progress: Vec<CyphalRxFrame>,
}

impl CyphalRxAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Discard all transfers in progress.
    pub fn clear(&mut self) {
        self.in_progress.clear();
    }

    /// Returns a transfer if it is completed by `packet`.
    pub fn push<const MTU: usize>(&mut self, packet: &CyphalRxPacket<MTU>) -> Result<Option<CyphalRxFrame>, CyphalError> {

        let payload: &[u8] = &packet.payload[..packet.payload_size];
        let position: Option<usize> = self.in_progress.iter().position(|x| x.xid == packet.xid);

        match packet.status.frame_type {
            CyphalRxPacketType::SignleFrame => {
                // The payload of a single frame is always padded to MTU. Use `payload_size` for the actual length.
                Ok(Some(CyphalRxFrame {
                    xid: packet.xid,
                    payload: packet.payload.to_vec(),
                    payload_size: packet.payload_size,
                    props: packet.props
                }))
            },
            CyphalRxPacketType::MultiFrameStart => {
                // If the previous transfer is still in progress, its last frame was lost.
                // It must be discarded, otherwise the following frames would be appended to it.
                if let Some(position) = position {
                    self.in_progress.swap_remove(position);
                }
                self.in_progress.push(CyphalRxFrame {
                    xid: packet.xid,
                    payload: payload.to_vec(),
                    payload_size: payload.len(),
                    props: packet.props
                });
                Ok(None)
            },
            CyphalRxPacketType::MultiFrameInProcess => {
                if let Some(position) = position {
                    let transfer: &mut CyphalRxFrame = &mut self.in_progress[position];
                    transfer.payload.extend(payload);
                    transfer.payload_size = transfer.payload.len();
                }
                Ok(None)
            },
            CyphalRxPacketType::MultiFrameEnd => {
                let Some(position) = position else { return Ok(None) };
                let mut transfer: CyphalRxFrame = self.in_progress.swap_remove(position);
                transfer.payload.extend(payload);

                // CRC of a payload followed by its CRC is always CRC_RESIDUE.
                // CRC must be handled after concatenation, because it can be split into the last two frames.
                if crc_add(CRC_INITIAL, transfer.payload.len(), &transfer.payload)? != CRC_RESIDUE {
                    return Err(CyphalError::CrcMismatch);
                }
                let payload_size: usize = transfer.payload.len()
                    .checked_sub(CRC_SIZE_BYTES as usize)
                    .ok_or(CyphalError::InvalidPayloadLength)?;
                transfer.payload.truncate(payload_size);
                transfer.payload_size = payload_size;
                Ok(Some(transfer))
            }
        }
    }
}
