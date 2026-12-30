use super::{CyphalError, CyphalMiddleware};
use super::defines::*;
use super::crc::{crc_add, crc_add_byte};

// Public functions
impl <const MTU: usize> CyphalMiddleware<MTU> {
    pub fn create_heartbeat_tx_data(&mut self) -> Result<Vec<CyphalTxPacket<MTU>>, CyphalError> {
        let hb_sbject_id: u16 = 0x1d55; // HeardBeat subject-ID.
        let transfer_data: CyphalTxPacketFrame = CyphalTxPacketFrame {
            props: CyphalTxProps {
                priority: CyphalPriority::Nominal,
                transfer_kind: CyphalTransferKind::Message,
                transfer_id: self.transfer_id,
                port_id: hb_sbject_id,
                remote_node_id: CYPHAL_NODE_ID_UNSET,
            },
            payload_size: 7,
            payload: vec![0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa1],
        };
        self.transfer_id = if self.transfer_id == 255 { 0 } else { self.transfer_id + 1 };
        self.create_packet(transfer_data)
    }

    pub fn create_message_data(
        &mut self,
        subject_id: u16,
        data: &[u8],
        data_size: usize
    ) -> Result<Vec<CyphalTxPacket<MTU>>, CyphalError> {
        let transfer_data: CyphalTxPacketFrame = CyphalTxPacketFrame {
            props: CyphalTxProps {
                priority: CyphalPriority::Nominal,
                transfer_kind: CyphalTransferKind::Message,
                transfer_id: self.transfer_id,
                port_id: subject_id,
                remote_node_id: CYPHAL_NODE_ID_UNSET,
            },
            payload_size: data_size,
            payload: Vec::from(data),
        };
        self.transfer_id = if self.transfer_id == 255 { 0 } else { self.transfer_id + 1 };
        self.create_packet(transfer_data)
    }

    pub fn create_request_data(
        &mut self,
        remote_node_id: u8,
        port_id: u16,
        data: &[u8],
        data_size: usize
    ) -> Result<Vec<CyphalTxPacket<MTU>>, CyphalError> {
        let transfer_data: CyphalTxPacketFrame = CyphalTxPacketFrame {
            props: CyphalTxProps {
                priority: CyphalPriority::Nominal,
                transfer_kind: CyphalTransferKind::Request,
                transfer_id: self.transfer_id,
                port_id,
                remote_node_id,
            },
            payload_size: data_size,
            payload: Vec::from(data),
        };
        self.transfer_id = if self.transfer_id == 255 { 0 } else { self.transfer_id + 1 };
        self.create_packet(transfer_data)
    }

    pub fn create_response_data(
        &mut self,
        remote_node_id: u8,
        port_id: u16,
        data: &[u8],
        data_size: usize
    ) -> Result<Vec<CyphalTxPacket<MTU>>, CyphalError> {
        let transfer_data: CyphalTxPacketFrame = CyphalTxPacketFrame {
            props: CyphalTxProps {
                priority: CyphalPriority::Nominal,
                transfer_kind: CyphalTransferKind::Response,
                transfer_id: self.transfer_id,
                port_id,
                remote_node_id,
            },
            payload_size: data_size,
            payload: Vec::from(data),
        };
        self.transfer_id = if self.transfer_id == 255 { 0 } else { self.transfer_id + 1 };
        self.create_packet(transfer_data)
    }
}

// Private functions
impl <const MTU: usize> CyphalMiddleware<MTU> {
    fn create_packet(&self, transfer_data: CyphalTxPacketFrame) -> Result<Vec<CyphalTxPacket<MTU>>, CyphalError> {
        let can_id: u32 = self.tx_make_can_id(&transfer_data, self.can_instance.node_id)?;
        if transfer_data.payload_size <= self.tx_get_presentation_layer_mtu() as usize {
            Ok(vec![self.handle_single_frame(can_id, &transfer_data)?])
        } else {
            self.handle_multi_frame(can_id, &transfer_data)
        }
    }

    fn handle_single_frame(&self, xid: u32, transfer_data: &CyphalTxPacketFrame) -> Result<CyphalTxPacket<MTU>, CyphalError> {
        if transfer_data.payload.len() != transfer_data.payload_size {
            return Err(CyphalError::InvalidPayloadLength);
        };

        let frame_payload_size: usize = Self::tx_round_frame_payload_sizeup(transfer_data.payload_size + 1)?;

        if frame_payload_size > self.can_instance.mtu_bytes {
            return Err(CyphalError::InvalidFrameLength);
        };

        let mut payload: [u8; MTU] = [0; MTU];
        for i in 0..transfer_data.payload_size {
            payload[i] = transfer_data.payload[i];
        }

        payload[frame_payload_size - 1] = Self::tx_make_tail_byte(true, true, INITIAL_TOGGLE_STATE, transfer_data.props.transfer_id);

        let payload_size: usize = frame_payload_size;
        
        Ok(CyphalTxPacket { xid, payload, payload_size })
    }

    fn handle_multi_frame(&self, xid: u32, transfer_data: &CyphalTxPacketFrame) -> Result<Vec<CyphalTxPacket<MTU>>, CyphalError> {

        let pl_mtu: u8 = self.tx_get_presentation_layer_mtu();

        let payload_size_with_crc: usize = transfer_data.payload_size + CRC_SIZE_BYTES as usize;
        let mut offset: usize = 0;
        let mut crc: TransferCRC = crc_add(CRC_INITIAL, transfer_data.payload_size, &transfer_data.payload)?;
        let mut start_of_transfer: bool = true;
        let mut toggle: bool = INITIAL_TOGGLE_STATE;

        let mut packets: Vec<CyphalTxPacket<MTU>> = vec![];

        while offset < payload_size_with_crc {
            let residual_payload_size: usize = payload_size_with_crc - offset;
            let frame_payload_size_with_tail: usize = if residual_payload_size < pl_mtu as usize {
                Self::tx_round_frame_payload_sizeup(residual_payload_size + 1)?
            } else {
                pl_mtu as usize + 1
            };

            let frame_payload_size: usize = frame_payload_size_with_tail - 1;

            let mut payload: [u8; MTU] = [0; MTU];
            
            let mut frame_offset: usize = 0;
            let payload_size_in_frame: usize = match offset < transfer_data.payload_size {
                true => std::cmp::min(transfer_data.payload_size - offset, frame_payload_size),
                false => 0
            };

            for i in 0..payload_size_in_frame {
                payload[i] = transfer_data.payload[i + offset];
            }

            frame_offset += payload_size_in_frame;
            offset += payload_size_in_frame;

            // Handle the last frame of the transfer: it is special because it also contains padding and CRC.
            if offset >= transfer_data.payload_size {
                // Insert padding -- only in the last frame. Don't forget to include padding into the CRC.
                while (frame_offset + CRC_SIZE_BYTES as usize) < frame_payload_size {
                    payload[frame_offset] = PADDING_BYTE_VALUE;
                    frame_offset += 1;
                    crc = crc_add_byte(crc, PADDING_BYTE_VALUE);
                }

                // Insert the CRC.
                if (frame_offset < frame_payload_size) && (offset == transfer_data.payload_size) {
                    payload[frame_offset] = (crc >> BITS_PER_BYTE) as u8;
                    frame_offset += 1;
                    offset += 1;
                }
                if (frame_offset < frame_payload_size) && (offset > transfer_data.payload_size) {
                    payload[frame_offset] = (crc & BYTE_MAX) as u8;
                    frame_offset += 1;
                    offset += 1;
                }
            }

            // Finalize the frame.
            payload[frame_offset] = Self::tx_make_tail_byte(start_of_transfer, offset >= payload_size_with_crc, toggle, transfer_data.props.transfer_id);

            start_of_transfer = false;
            toggle = !toggle;
    
            packets.push(CyphalTxPacket {
                xid,
                payload,
                payload_size: frame_payload_size_with_tail
            });
        }

        Ok(packets)
    }

    fn tx_get_presentation_layer_mtu(&self) -> u8 {
        const MAX_INDEX: u8 = 64;
        let mtu: u8 = if self.can_instance.mtu_bytes < (CYPHAL_MTU_CAN_CLASSIC as usize) {
            CYPHAL_MTU_CAN_CLASSIC
        } else if self.can_instance.mtu_bytes < (MAX_INDEX as usize) {
            CAN_DLC_TO_DLEN[CAN_DLEN_TO_DLC[self.can_instance.mtu_bytes as usize] as usize]
        } else {
            CAN_DLC_TO_DLEN[CAN_DLEN_TO_DLC[MAX_INDEX as usize] as usize]
        };
        mtu - 1
    }

    fn tx_make_message_session_specifier(
        subject_id: u16,
        src_node_id: u8
    ) -> Result<u32, CyphalError> {
        if src_node_id > CYPHAL_NODE_ID_MAX {
            return Err(CyphalError::InvalidNodeId)
        };
        if subject_id > CYPHAL_SUBJECT_ID_MAX {
            return Err(CyphalError::InvalidSubjectId)
        };

        let tmp: u32 = subject_id as u32 | (CYPHAL_SUBJECT_ID_MAX + 1) as u32 | ((CYPHAL_SUBJECT_ID_MAX + 1) * 2) as u32;
        Ok(src_node_id as u32 | (tmp << OFFSET_SUBJECT_ID))
    }

    fn tx_make_service_session_specifier(
        service_id: CyphalPortID,
        request_not_response: bool,
        src_node_id: CyphalNodeID,
        dst_node_id: CyphalNodeID,
    ) -> Result<u32, CyphalError> {
        if src_node_id > CYPHAL_NODE_ID_MAX {
            return Err(CyphalError::InvalidNodeId);
        }
        if dst_node_id > CYPHAL_NODE_ID_MAX {
            return Err(CyphalError::InvalidNodeId);
        }
        if service_id > CYPHAL_SERVICE_ID_MAX {
            return Err(CyphalError::InvalidServiceId);
        }
        let mut ret: u32 = 0;
        ret |= src_node_id as u32;
        ret |= (dst_node_id as u32) << OFFSET_DST_NODE_ID;
        ret |= (service_id as u32) << OFFSET_SERVICE_ID;
        ret |= if request_not_response { FLAG_REQUEST_NOT_RESPONSE } else { 0 };
        ret |= FLAG_SERVICE_NOT_MESSAGE;

        Ok(ret)
    }
    
    fn tx_make_can_id(&self, transfer_data: &CyphalTxPacketFrame, local_node_id: u8) -> Result<u32, CyphalError> {
        let props: &CyphalTxProps = &transfer_data.props;

        let session_specifier: u32 = match props.transfer_kind {
            CyphalTransferKind::Message if local_node_id <= CYPHAL_NODE_ID_MAX => {
                Self::tx_make_message_session_specifier(props.port_id, local_node_id)?
            },
            CyphalTransferKind::Message => {
                // Anonymous multi-frame message transfers are not allowed.
                if transfer_data.payload_size > self.tx_get_presentation_layer_mtu() as usize {
                    return Err(CyphalError::AnonymousTransferNotAllowed);
                }
                let crc: u16 = crc_add(CRC_INITIAL, transfer_data.payload_size, &transfer_data.payload)?;
                let pseudo_node_id: u8 = (crc & CYPHAL_NODE_ID_MAX as u16) as u8;
                Self::tx_make_message_session_specifier(props.port_id, pseudo_node_id)? | FLAG_ANONYMOUS_MESSAGE
            },
            CyphalTransferKind::Request | CyphalTransferKind::Response => {
                // Anonymous service transfers are not allowed.
                if local_node_id > CYPHAL_NODE_ID_MAX {
                    return Err(CyphalError::AnonymousTransferNotAllowed);
                }
                Self::tx_make_service_session_specifier(
                    props.port_id,
                    props.transfer_kind == CyphalTransferKind::Request,
                    local_node_id,
                    props.remote_node_id
                )?
            },
        };

        Ok(session_specifier | ((props.priority as u32) << OFFSET_PRIORITY))
    }

    fn tx_round_frame_payload_sizeup(x: usize) -> Result<usize, CyphalError> {
        if x >= 65 {
            return Err(CyphalError::InvalidFrameLength);
        };
        Ok(CAN_DLC_TO_DLEN[CAN_DLEN_TO_DLC[x] as usize] as usize)
    }

    fn tx_make_tail_byte(start_of_transfer: bool, end_of_transfer: bool, toggle: bool, transfer_id: CyphalTransferID) -> u8 {
        let mut ret: u8 = 0;
        ret |= if start_of_transfer { TAIL_START_OF_TRANSFER } else { 0 };
        ret |= if end_of_transfer { TAIL_END_OF_TRANSFER } else { 0 };
        ret |= if toggle { TAIL_TOGGLE } else { 0 };
        ret |= transfer_id & CYPHAL_TRANSFER_ID_MAX;

        ret
    }
}
